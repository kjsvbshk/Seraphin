//! Impresión de HTML a PDF con WKWebView en una ventana oculta SIN red (equivalente macOS de
//! `print_to_pdf.rs`; único camino de la app para HTML/EPUB → PDF en mac).
//!
//! Modelo de seguridad (el HTML es contenido no confiable):
//! - La ventana (`print-<n>`) no figura en ninguna capability (ver `tests/config.rs`): su página
//!   no tiene IPC con Rust. JavaScript de la página desactivado (`allowsContentJavaScript`).
//! - La página se carga con `loadFileURL:allowingReadAccessToURL:` limitado a la carpeta del
//!   HTML: WebKit no deja leer fuera de ella (`../`, `file:///…`). Una carpeta demasiado amplia
//!   no llega aquí: `WebViewEngine` imprime una copia del HTML.
//! - Una `WKContentRuleList` (compilada en una carpeta temporal propia, nunca en `~/Library`)
//!   bloquea TODA petición que no sea `file:`, `data:`, `blob:` o `about:`: `http(s)`, `ws(s)`,
//!   `ftp` y los esquemas propios de la app (`tauri`, `ipc`, `spdf`, que wry registra en todo
//!   webview). Además, `file:` queda bloqueado dentro de marcos (`iframe`, `object`, `embed`),
//!   como en Windows. Si la lista no compila, no se carga nada (falla cerrado).
//! - El delegado de navegación solo deja pasar la primera navegación, la de la página
//!   ([`is_allowed_navigation`]); enlaces, `meta refresh` y redirecciones se cancelan, y los
//!   marcos solo admiten `about:`, `data:` y `blob:`.
//! - Cancelación y tiempo límite: se sondean cada 50 ms y la ventana se destruye al soltarse.
//!
//! Impresión: `WKWebView printOperationWithPrintInfo:` con `NSPrintSaveJob` a archivo (A4,
//! márgenes de 1 cm, sin diálogos), ejecutada en el hilo principal. La vista recibe tamaño A4
//! (sin él WebKit imprime páginas en blanco). Mientras `runOperation` corre, el hilo principal
//! está ocupado: la cancelación se atiende al terminar.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSPrintInfo, NSPrintJobSavingURL, NSPrintSaveJob, NSPrintingPaginationMode, NSView, NSWindow,
};
use objc2_foundation::{
    NSCopying, NSError, NSMutableDictionary, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString, NSURL,
};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKNavigation, WKNavigationAction,
    WKNavigationActionPolicy, WKNavigationDelegate, WKWebView, WKWebpagePreferences,
};
use sp_convert::{Availability, HtmlPrinter};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TempWorkspace};
use std::cell::Cell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use tauri::{AppHandle, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use url::Url;

/// Etiqueta de las ventanas de impresión (prefijo); no está en ninguna capability.
pub const PRINT_WINDOW_PREFIX: &str = "print-";
/// A4 en puntos.
const A4_WIDTH_PT: f64 = 595.276;
const A4_HEIGHT_PT: f64 = 841.89;
/// Márgenes de 1 cm en puntos.
const MARGIN_PT: f64 = 72.0 / 2.54;
/// Tope duro de una impresión, por si la tarea no tiene tiempo límite.
const HARD_LIMIT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(50);

/// Reglas de contenido: todo bloqueado salvo esquemas locales; `file:` también fuera de los
/// marcos. (`ignore-previous-rules` solo afecta a las reglas anteriores de la lista.)
const RULES: &str = r#"[
 {"trigger":{"url-filter":".*"},"action":{"type":"block"}},
 {"trigger":{"url-filter":"^file:"},"action":{"type":"ignore-previous-rules"}},
 {"trigger":{"url-filter":"^data:"},"action":{"type":"ignore-previous-rules"}},
 {"trigger":{"url-filter":"^blob:"},"action":{"type":"ignore-previous-rules"}},
 {"trigger":{"url-filter":"^about:"},"action":{"type":"ignore-previous-rules"}},
 {"trigger":{"url-filter":"^file:","load-context":["child-frame"]},"action":{"type":"block"}}
]"#;

static NEXT_WINDOW: AtomicU64 = AtomicU64::new(0);

/// ¿Puede esta navegación continuar? `main_frame` distingue la página de un marco; `page` es el
/// archivo HTML pedido y `started` si ya se aceptó la navegación de la página. Solo la primera
/// navegación de marco principal, a ese archivo, y los marcos con contenido en línea.
pub fn is_allowed_navigation(uri: &str, page: &Path, main_frame: bool, started: bool) -> bool {
    let lower = uri.trim().to_ascii_lowercase();
    if lower == "about:blank" {
        return true;
    }
    if !main_frame {
        return lower.starts_with("about:")
            || lower.starts_with("data:")
            || lower.starts_with("blob:");
    }
    !started
        && Url::parse(uri)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .is_some_and(|p| p == page)
}

enum Event {
    Loaded(Result<(), String>),
    Printed(Result<(), String>),
    SetupFailed(String),
}

struct DelegateState {
    page: PathBuf,
    scripts: bool,
    started: Cell<bool>,
    reported: Cell<bool>,
    tx: Sender<Event>,
}

impl DelegateState {
    fn report(&self, r: Result<(), String>) {
        if self.started.get() && !self.reported.replace(true) {
            let _ = self.tx.send(Event::Loaded(r));
        }
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SeraphinPrintDelegate"]
    #[ivars = DelegateState]
    struct PrintDelegate;

    unsafe impl NSObjectProtocol for PrintDelegate {}

    unsafe impl WKNavigationDelegate for PrintDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:preferences:decisionHandler:))]
        unsafe fn decide(
            &self,
            _web_view: &WKWebView,
            action: &WKNavigationAction,
            preferences: &WKWebpagePreferences,
            handler: &block2::DynBlock<
                dyn Fn(WKNavigationActionPolicy, NonNull<WKWebpagePreferences>),
            >,
        ) {
            let st = self.ivars();
            let uri = unsafe { action.request().URL() }
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();
            // Sin marco de destino (ventana nueva) no hay navegación que permitir.
            let main_frame = unsafe { action.targetFrame() }.map(|f| unsafe { f.isMainFrame() });
            let allowed = main_frame
                .is_some_and(|m| is_allowed_navigation(&uri, &st.page, m, st.started.get()));
            if allowed && main_frame == Some(true) && !uri.eq_ignore_ascii_case("about:blank") {
                st.started.set(true);
            }
            unsafe { preferences.setAllowsContentJavaScript(st.scripts) };
            let policy = if allowed {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            };
            handler.call((policy, NonNull::from(preferences)));
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        unsafe fn did_finish(&self, web_view: &WKWebView, _nav: Option<&WKNavigation>) {
            let st = self.ivars();
            let on_page = unsafe { web_view.URL() }
                .and_then(|u| u.absoluteString())
                .and_then(|s| Url::parse(&s.to_string()).ok())
                .and_then(|u| u.to_file_path().ok())
                .is_some_and(|p| p == st.page);
            if on_page && !unsafe { web_view.isLoading() } {
                st.report(Ok(()));
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        unsafe fn did_fail(&self, _w: &WKWebView, _n: Option<&WKNavigation>, e: &NSError) {
            self.ivars()
                .report(Err(e.localizedDescription().to_string()));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        unsafe fn did_fail_provisional(
            &self,
            _w: &WKWebView,
            _n: Option<&WKNavigation>,
            e: &NSError,
        ) {
            self.ivars()
                .report(Err(e.localizedDescription().to_string()));
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        unsafe fn terminated(&self, _w: &WKWebView) {
            self.ivars().report(Err("el proceso web terminó".into()));
        }
    }
);

define_class!(
    /// Recibe el fin de la operación de impresión (`didRunSelector`).
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SeraphinPrintDone"]
    #[ivars = Sender<Event>]
    struct PrintDone;

    impl PrintDone {
        #[unsafe(method(printOperationDidRun:success:contextInfo:))]
        fn did_run(&self, _op: &AnyObject, success: bool, _ctx: *mut c_void) {
            let _ = self.ivars().send(Event::Printed(if success {
                Ok(())
            } else {
                Err("WKWebView no pudo imprimir".into())
            }));
        }
    }
);

impl PrintDone {
    fn new(mtm: MainThreadMarker, tx: Sender<Event>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(tx);
        unsafe { msg_send![super(this), init] }
    }
}

impl PrintDelegate {
    fn new(mtm: MainThreadMarker, state: DelegateState) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(state);
        unsafe { msg_send![super(this), init] }
    }
}

/// Destruye la ventana oculta al salir de `print` por cualquier camino.
struct CloseOnDrop(WebviewWindow);
impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        let _ = self.0.destroy();
    }
}

/// Impresor HTML → PDF con WKWebView sobre una ventana Tauri oculta.
pub struct WkWebViewPrinter {
    app: AppHandle,
    scripts: bool,
}

impl WkWebViewPrinter {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            scripts: false,
        }
    }

    /// Solo para pruebas (feature `test-util`): deja el JavaScript activo para comprobar que las
    /// reglas de contenido bloquean también lo que intente un script.
    #[cfg(feature = "test-util")]
    pub fn with_scripts_for_test(mut self) -> Self {
        self.scripts = true;
        self
    }
}

fn engine_failed(e: impl std::fmt::Display) -> SpError {
    SpError::with_detail(ErrorCode::EngineFailed, e.to_string())
}

/// Espera el evento que `pick` reconoce, sondeando cancelación y tiempo límite.
fn wait(
    rx: &mpsc::Receiver<Event>,
    ctx: &JobCtx,
    started: Instant,
    pick: impl Fn(Event) -> Option<Result<(), String>>,
) -> SpResult<()> {
    loop {
        ctx.check()?;
        if started.elapsed() > HARD_LIMIT {
            return Err(SpError::new(ErrorCode::Timeout));
        }
        match rx.recv_timeout(POLL) {
            Ok(ev) => {
                if let Some(r) = pick(ev) {
                    return r.map_err(engine_failed);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(SpError::with_detail(
                    ErrorCode::EngineFailed,
                    "la ventana de impresión se cerró",
                ));
            }
        }
    }
}

impl HtmlPrinter for WkWebViewPrinter {
    fn print(&self, html_file: &Path, out_pdf: &Path, ctx: &JobCtx) -> SpResult<()> {
        ctx.check()?;
        let page = dunce::canonicalize(html_file)?;
        let folder = page
            .parent()
            .ok_or_else(|| SpError::with_detail(ErrorCode::Unsupported, "carpeta del HTML"))?
            .to_path_buf();
        let label = format!(
            "{PRINT_WINDOW_PREFIX}{}",
            NEXT_WINDOW.fetch_add(1, Ordering::Relaxed)
        );
        let blank = Url::parse("about:blank").map_err(engine_failed)?;
        let window = WebviewWindowBuilder::new(&self.app, label, WebviewUrl::External(blank))
            .visible(false)
            .decorations(false)
            .skip_taskbar(true)
            .focused(false)
            .incognito(true)
            .inner_size(A4_WIDTH_PT, A4_HEIGHT_PT)
            .build()
            .map_err(engine_failed)?;
        let window = CloseOnDrop(window);
        // Carpeta propia para las reglas compiladas (se borra al salir).
        let ws = TempWorkspace::new("sp-wkrules")?;

        let (tx, rx) = mpsc::channel::<Event>();
        let setup = Setup {
            page,
            folder,
            rules_dir: ws.path().to_path_buf(),
            scripts: self.scripts,
            tx: tx.clone(),
        };
        window
            .0
            .with_webview(move |wv| {
                let tx = setup.tx.clone();
                // SAFETY: `inner()` es el WKWebView de Tauri; el cierre corre en el hilo principal.
                if let Err(e) = unsafe { lock_down_and_navigate(wv.inner(), setup) } {
                    let _ = tx.send(Event::SetupFailed(e));
                }
            })
            .map_err(engine_failed)?;

        let started = Instant::now();
        wait(&rx, ctx, started, |e| match e {
            Event::Loaded(r) => Some(r),
            Event::SetupFailed(e) => Some(Err(e)),
            Event::Printed(_) => None,
        })?;

        ctx.progress(0.6, "generando el PDF");
        let target = out_pdf.to_path_buf();
        let print_tx = tx.clone();
        window
            .0
            .with_webview(move |wv| {
                // SAFETY: igual que arriba.
                let res =
                    unsafe { print_to_file(wv.inner(), wv.ns_window(), &target, print_tx.clone()) };
                if let Err(e) = res {
                    let _ = print_tx.send(Event::Printed(Err(e)));
                }
            })
            .map_err(engine_failed)?;
        wait(&rx, ctx, started, |e| match e {
            Event::Printed(r) => Some(r),
            _ => None,
        })?;
        drop(window);
        if std::fs::metadata(out_pdf).is_ok_and(|m| m.len() > 0) {
            Ok(())
        } else {
            Err(SpError::with_detail(
                ErrorCode::EngineFailed,
                "WKWebView no escribió el PDF",
            ))
        }
    }

    fn probe(&self) -> Availability {
        // WKWebView es requisito de la propia aplicación (Tauri): si arrancó, está.
        Availability::Ready
    }
}

struct Setup {
    page: PathBuf,
    folder: PathBuf,
    rules_dir: PathBuf,
    scripts: bool,
    tx: Sender<Event>,
}

/// Instala el delegado y las reglas de contenido y, solo cuando las reglas están activas, carga
/// la página.
///
/// # Safety
/// `ptr` debe ser el `WKWebView` vivo que entrega Tauri y la llamada, del hilo principal.
unsafe fn lock_down_and_navigate(ptr: *mut c_void, setup: Setup) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("no es el hilo principal")?;
    let webview: Retained<WKWebView> =
        unsafe { Retained::retain(ptr.cast::<WKWebView>()) }.ok_or("sin WKWebView")?;
    // Vista con tamaño de página: sin él WebKit imprime páginas en blanco.
    let view: &NSView = &webview;
    view.setFrame(NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(A4_WIDTH_PT, A4_HEIGHT_PT),
    ));

    let delegate = PrintDelegate::new(
        mtm,
        DelegateState {
            page: setup.page.clone(),
            scripts: setup.scripts,
            started: Cell::new(false),
            reported: Cell::new(false),
            tx: setup.tx.clone(),
        },
    );
    unsafe {
        webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // El delegado es una referencia débil: vive lo que el webview.
        static KEY: u8 = 0;
        objc2::ffi::objc_setAssociatedObject(
            Retained::as_ptr(&webview).cast_mut().cast::<AnyObject>(),
            (&raw const KEY).cast::<c_void>(),
            Retained::as_ptr(&delegate).cast_mut().cast::<AnyObject>(),
            objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );
    }

    let store_url = NSURL::from_directory_path(&setup.rules_dir).ok_or("carpeta de reglas")?;
    let store = unsafe { WKContentRuleListStore::storeWithURL(Some(&store_url), mtm) }
        .ok_or("no se pudo crear el almacén de reglas")?;
    let file_url = NSURL::from_file_path(&setup.page).ok_or("ruta de la página")?;
    let folder_url = NSURL::from_directory_path(&setup.folder).ok_or("carpeta de la página")?;
    let tx = setup.tx.clone();
    let wv = webview.clone();
    let store_keep = store.clone();
    let done = RcBlock::new(move |list: *mut WKContentRuleList, err: *mut NSError| {
        let _keep = &store_keep;
        // Falla cerrado: sin lista no se carga nada.
        let Some(list) = (unsafe { list.as_ref() }) else {
            let msg = unsafe { err.as_ref() }.map_or_else(
                || "reglas sin compilar".into(),
                |e| e.localizedDescription().to_string(),
            );
            let _ = tx.send(Event::SetupFailed(msg));
            return;
        };
        unsafe {
            wv.configuration()
                .userContentController()
                .addContentRuleList(list);
            let _ = wv.loadFileURL_allowingReadAccessToURL(&file_url, &folder_url);
        }
    });
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&NSString::from_str("seraphin-print")),
            Some(&NSString::from_str(RULES)),
            Some(&done),
        );
    }
    Ok(())
}

/// Lanza la impresión a archivo (A4, márgenes de 1 cm, sin diálogos) y espera a que termine.
///
/// # Safety
/// Igual que [`lock_down_and_navigate`].
unsafe fn print_to_file(
    ptr: *mut c_void,
    window: *mut c_void,
    out: &Path,
    tx: Sender<Event>,
) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("no es el hilo principal")?;
    let webview = unsafe { ptr.cast::<WKWebView>().as_ref() }.ok_or("sin WKWebView")?;
    let window = unsafe { window.cast::<NSWindow>().as_ref() }.ok_or("sin NSWindow")?;
    let info = NSPrintInfo::new();
    info.setPaperSize(NSSize::new(A4_WIDTH_PT, A4_HEIGHT_PT));
    info.setTopMargin(MARGIN_PT);
    info.setBottomMargin(MARGIN_PT);
    info.setLeftMargin(MARGIN_PT);
    info.setRightMargin(MARGIN_PT);
    info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
    info.setVerticalPagination(NSPrintingPaginationMode::Automatic);
    info.setJobDisposition(unsafe { NSPrintSaveJob });
    let url = NSURL::from_file_path(out).ok_or("ruta de salida")?;
    let dict: Retained<NSMutableDictionary<NSString, AnyObject>> = unsafe { info.dictionary() };
    unsafe {
        dict.setObject_forKey(
            &url,
            ProtocolObject::<dyn NSCopying>::from_ref(NSPrintJobSavingURL),
        );
    }
    let op = unsafe { webview.printOperationWithPrintInfo(&info) };
    op.setShowsPrintPanel(false);
    op.setShowsProgressPanel(false);
    // `runOperation` síncrono bloquea el hilo principal y WebKit no llega a paginar (se cuelga):
    // la variante modal por ventana deja el bucle de eventos libre y avisa al terminar.
    let done = PrintDone::new(mtm, tx);
    unsafe {
        // El delegado no lo retiene la operación: vive lo que el webview.
        static KEY: u8 = 0;
        objc2::ffi::objc_setAssociatedObject(
            ptr.cast::<AnyObject>(),
            (&raw const KEY).cast::<c_void>(),
            Retained::as_ptr(&done).cast_mut().cast::<AnyObject>(),
            objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );
        op.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
            window,
            Some(&done),
            Some(sel!(printOperationDidRun:success:contextInfo:)),
            std::ptr::null_mut(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_the_page_and_inline_frames_pass() {
        let page = Path::new("/tmp/a b/página.html");
        let url = Url::from_file_path(page).unwrap().to_string();
        assert!(is_allowed_navigation("about:blank", page, true, false));
        assert!(is_allowed_navigation(&url, page, true, false));
        // Segunda navegación (enlace, refresh, redirección): fuera.
        assert!(!is_allowed_navigation(&url, page, true, true));
        for bad in [
            "http://127.0.0.1:80/x.html",
            "https://example.com/",
            "file:///etc/passwd",
            "file:///tmp/a%20b/otra.html",
            "data:text/html,x",
            "tauri://localhost/",
            "",
        ] {
            assert!(!is_allowed_navigation(bad, page, true, false), "{bad}");
        }
        // Marcos: solo contenido en línea.
        assert!(is_allowed_navigation("about:srcdoc", page, false, true));
        assert!(is_allowed_navigation("data:text/html,x", page, false, true));
        assert!(is_allowed_navigation("blob:null/x", page, false, true));
        assert!(!is_allowed_navigation(&url, page, false, true));
        assert!(!is_allowed_navigation(
            "https://example.com/",
            page,
            false,
            true
        ));
    }
}
