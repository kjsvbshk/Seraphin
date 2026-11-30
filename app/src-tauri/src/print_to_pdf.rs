//! Impresión de HTML a PDF con WebView2 en una ventana oculta SIN red (único camino de la app
//! para HTML/EPUB → PDF).
//!
//! Modelo de seguridad (el HTML es contenido no confiable):
//! - La ventana (`print-<n>`) no figura en ninguna capability (ver `tests/config.rs`): su página
//!   no tiene IPC con Rust. Además, el JavaScript está desactivado.
//! - La página se sirve desde un host virtual (`https://seraphin-print.invalid/…`) asociado a la
//!   carpeta del archivo (`SetVirtualHostNameToFolderMapping`, solo lectura). Esas peticiones NO
//!   pasan por `WebResourceRequested`: las acota el propio WebView2 con el mapeo de carpeta (ni
//!   `../` ni `file:///…` salen de ella; una página con origen `https` no puede cargar `file:`).
//! - Los demás documentos de esa carpeta no se pueden incrustar: `FrameNavigationStarting` cancela
//!   todo marco (`iframe`, `object`, `embed`) que no sea `about:`, `data:` o `blob:`. Imágenes,
//!   CSS y tipografías de la carpeta sí cargan (son subrecursos). Una carpeta demasiado amplia
//!   (raíz de unidad o recurso compartido, perfil de usuario y su carpeta madre) no se mapea:
//!   `WebViewEngine` imprime una copia del HTML.
//! - Un filtro `WebResourceRequested` sobre `*` (todos los contextos) responde 403 vacío a toda
//!   petición que llegue al navegador y no sea de `data:`, `blob:` o `about:`. Nada llega a la
//!   red; además, el navegador usa un proxy inexistente (ver `BROWSER_ARGS`).
//! - `NavigationStarting` solo deja pasar la primera navegación (a la página); lo demás se
//!   cancela. Ventanas nuevas, descargas y permisos se deniegan; sin menús ni herramientas de
//!   desarrollo; perfil InPrivate propio.
//! - Esquemas propios de la app: Tauri registra `spdf`, `tauri` e `ipc` en TODO webview, también
//!   en este. `spdf` (páginas de los PDF abiertos) responde 403 salvo al webview `main`
//!   (`protocol::serve_for`); `ipc` exige capability y esta ventana no tiene ninguna; los
//!   recursos de `tauri.localhost` y `spdf` quedan bloqueados por el filtro (`tests/print_html.rs`).
//! - Cancelación y tiempo límite del trabajo: se sondean cada 50 ms y la ventana se destruye.

use sp_convert::{Availability, HtmlPrinter};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use tauri::{AppHandle, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use url::Url;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS, COREWEBVIEW2_PERMISSION_STATE_DENY,
    COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, ICoreWebView2,
    ICoreWebView2_3, ICoreWebView2_4, ICoreWebView2_7, ICoreWebView2Environment,
    ICoreWebView2Environment6,
};
use webview2_com::{
    DownloadStartingEventHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, PrintToPdfCompletedHandler,
    WebResourceRequestedEventHandler, take_pwstr,
};
use windows::Win32::System::Com::IStream;
use windows::core::{BOOL, HSTRING, Interface, PWSTR, w};

/// Host virtual de la página (nunca se resuelve por DNS: lo intercepta WebView2).
pub const PRINT_HOST: &str = "seraphin-print.invalid";
/// Etiqueta de las ventanas de impresión (prefijo); no está en ninguna capability.
pub const PRINT_WINDOW_PREFIX: &str = "print-";
/// A4 en pulgadas.
const A4_WIDTH_IN: f64 = 8.27;
const A4_HEIGHT_IN: f64 = 11.69;
/// Márgenes de 1 cm en pulgadas.
const MARGIN_IN: f64 = 1.0 / 2.54;
/// Tope duro de una impresión, por si la tarea no tiene tiempo límite.
const HARD_LIMIT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(50);

const PROFILE_PREFIX: &str = "seraphin-print-";

/// Argumentos del navegador de las ventanas de impresión. Las peticiones de recursos las filtra
/// `WebResourceRequested`, pero Chromium también abre conexiones TCP/TLS «especulativas»
/// (preconexión del analizador de precarga) hacia los orígenes que ve en la página, sin llegar a
/// pedir nada: eso filtraría que se abrió el documento. Todo el tráfico del navegador se manda a
/// un proxy inexistente (también el de bucle local) y no se resuelve ningún nombre.
/// El proxy no alcanza al inicio de sesión silencioso con la cuenta de Windows, que usa su propia
/// pila HTTP: hay que apagarlo (`msOneAuthWAM,msForceOneAuthWAM`; la ventana principal, en
/// `tauri.conf.json`). Aquí se apaga por precaución: el perfil se reutiliza entre impresiones.
pub const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,msOneAuthWAM,msForceOneAuthWAM --proxy-server=http://0.0.0.0:1 --proxy-bypass-list=<-loopback> --host-resolver-rules=\"MAP * ~NOTFOUND\" --force-webrtc-ip-handling-policy=disable_non_proxied_udp --disable-background-networking";

/// ¿Sigue vivo el proceso `pid`?
fn pid_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: solo se abre y se cierra un manejador de consulta.
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

/// Borra los perfiles de impresión que dejaron ejecuciones anteriores: ni el de este proceso ni
/// los de procesos que siguen vivos.
fn sweep_old_profiles(base: &Path) {
    let own = std::process::id();
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_string_lossy()
            .strip_prefix(PROFILE_PREFIX)
            .and_then(|p| p.parse::<u32>().ok())
        else {
            continue;
        };
        if pid != own && !pid_alive(pid) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

static NEXT_WINDOW: AtomicU64 = AtomicU64::new(0);

/// ¿Puede esta petición salir de la ventana de impresión? Solo el host virtual (la carpeta del
/// HTML) y los esquemas locales `data:`, `blob:` y `about:`.
pub fn is_allowed_request(uri: &str) -> bool {
    let lower = uri.trim().to_ascii_lowercase();
    if lower.starts_with("data:") || lower.starts_with("blob:") || lower.starts_with("about:") {
        return true;
    }
    let Ok(u) = Url::parse(uri) else {
        return false;
    };
    if u.scheme() != "https"
        || !u
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case(PRINT_HOST))
    {
        return false;
    }
    // Solo defensa en profundidad: las peticiones al host virtual no llegan a este filtro (las
    // resuelve el mapeo de carpeta de WebView2), así que esta comprobación es inalcanzable en la
    // práctica. Sin separadores ni flujos escondidos en la ruta (`%5c`, `%2f`, `%00`, `:`).
    let path = u.path().to_ascii_lowercase();
    !(path.contains("%5c") || path.contains("%2f") || path.contains("%00") || path.contains(':'))
}

/// ¿Es `uri` una navegación de página al host virtual? (compara host, no la cadena exacta: los
/// nombres con `{`, `^`… se codifican distinto según quién los escriba).
fn is_page_navigation(uri: &str) -> bool {
    Url::parse(uri).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case(PRINT_HOST))
    })
}

/// URL de la página dentro del host virtual.
fn page_url(html_file: &Path) -> SpResult<Url> {
    let name = html_file
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| SpError::with_detail(ErrorCode::Unsupported, "nombre de archivo"))?;
    let mut url = Url::parse(&format!("https://{PRINT_HOST}/"))
        .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, e.to_string()))?;
    url.path_segments_mut()
        .map_err(|()| SpError::new(ErrorCode::EngineFailed))?
        .push(name);
    Ok(url)
}

/// Resultado de cada fase, enviado desde los manejadores COM (hilo de la interfaz).
enum Event {
    Loaded(Result<(), String>),
    Printed(Result<(), String>),
    SetupFailed(String),
}

/// Destruye la ventana oculta al salir de `print` por cualquier camino.
struct CloseOnDrop(WebviewWindow);
impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        let _ = self.0.destroy();
    }
}

/// Impresor HTML → PDF con WebView2 sobre una ventana Tauri oculta.
pub struct WebView2Printer {
    app: AppHandle,
    scripts: bool,
    /// Perfil propio de WebView2 de las ventanas de impresión (distinto del de la ventana
    /// principal: otros argumentos de navegador exigen otro entorno).
    profile: PathBuf,
}

impl WebView2Printer {
    pub fn new(app: AppHandle) -> Self {
        let base = std::env::temp_dir();
        sweep_old_profiles(&base);
        Self {
            app,
            scripts: false,
            profile: base.join(format!("{PROFILE_PREFIX}{}", std::process::id())),
        }
    }

    /// Solo para pruebas (feature `test-util`): deja el JavaScript activo para comprobar que el
    /// filtro de red bloquea también lo que intente un script. La aplicación nunca lo compila.
    #[cfg(feature = "test-util")]
    pub fn with_scripts_for_test(mut self) -> Self {
        self.scripts = true;
        self
    }
}

impl HtmlPrinter for WebView2Printer {
    fn print(&self, html_file: &Path, out_pdf: &Path, ctx: &JobCtx) -> SpResult<()> {
        ctx.check()?;
        let folder = html_file
            .parent()
            .ok_or_else(|| SpError::with_detail(ErrorCode::Unsupported, "carpeta del HTML"))?;
        let folder = dunce::canonicalize(folder)?;
        let url = page_url(html_file)?;
        let label = format!(
            "{PRINT_WINDOW_PREFIX}{}",
            NEXT_WINDOW.fetch_add(1, Ordering::Relaxed)
        );
        let blank = Url::parse("about:blank")
            .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, e.to_string()))?;
        let window = WebviewWindowBuilder::new(&self.app, label, WebviewUrl::External(blank))
            .visible(false)
            .decorations(false)
            .skip_taskbar(true)
            .focused(false)
            .incognito(true)
            .data_directory(self.profile.clone())
            .additional_browser_args(BROWSER_ARGS)
            .inner_size(800.0, 600.0)
            .build()
            .map_err(engine_failed)?;
        let window = CloseOnDrop(window);

        let (tx, rx) = mpsc::channel::<Event>();
        let setup = Setup {
            folder: folder.to_string_lossy().into_owned(),
            url: url.to_string(),
            scripts: self.scripts,
            tx: tx.clone(),
        };
        window
            .0
            .with_webview(move |wv| {
                let tx = setup.tx.clone();
                let env = wv.environment();
                let result = core_of(&wv)
                    .and_then(|core| unsafe { lock_down_and_navigate(&core, &env, &setup) });
                if let Err(e) = result {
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
                let tx = print_tx.clone();
                let res = core_of(&wv)
                    .and_then(|core| unsafe { start_print(&core, &wv.environment(), &target, tx) });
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
                "WebView2 no escribió el PDF",
            ))
        }
    }

    fn probe(&self) -> Availability {
        // WebView2 es requisito de la propia aplicación (Tauri): si arrancó, está.
        Availability::Ready
    }
}

fn core_of(wv: &tauri::webview::PlatformWebview) -> Result<ICoreWebView2, String> {
    // SAFETY: el controlador lo entrega Tauri y se usa en el hilo de la interfaz.
    unsafe { wv.controller().CoreWebView2() }.map_err(|e| e.to_string())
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

struct Setup {
    folder: String,
    url: String,
    scripts: bool,
    tx: Sender<Event>,
}

/// Configura el WebView2 (sin red, sin scripts, sin salidas) y navega a la página.
///
/// # Safety
/// Llamar solo desde el hilo de la interfaz, con `core` y `env` vivos (los entrega Tauri).
unsafe fn lock_down_and_navigate(
    core: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    setup: &Setup,
) -> Result<(), String> {
    let err = |e: windows::core::Error| e.to_string();
    unsafe {
        let settings = core.Settings().map_err(err)?;
        settings.SetIsScriptEnabled(setup.scripts).map_err(err)?;
        settings.SetAreDevToolsEnabled(false).map_err(err)?;
        settings
            .SetAreDefaultContextMenusEnabled(false)
            .map_err(err)?;
        settings.SetIsWebMessageEnabled(false).map_err(err)?;
        settings.SetAreHostObjectsAllowed(false).map_err(err)?;
        settings
            .SetAreDefaultScriptDialogsEnabled(false)
            .map_err(err)?;
        settings.SetIsStatusBarEnabled(false).map_err(err)?;
        settings.SetIsZoomControlEnabled(false).map_err(err)?;

        let mut token = 0i64;

        // Toda petición que no sea del host virtual o de un esquema local recibe un 403 vacío.
        core.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
            .map_err(err)?;
        let env_for_block = env.clone();
        core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut uri = PWSTR::null();
                args.Request()?.Uri(&mut uri)?;
                if !is_allowed_request(&take_pwstr(uri)) {
                    let response = env_for_block.CreateWebResourceResponse(
                        None::<&IStream>,
                        403,
                        w!("Blocked"),
                        w!(""),
                    )?;
                    args.SetResponse(&response)?;
                }
                Ok(())
            })),
            &mut token,
        )
        .map_err(err)?;

        // Solo la navegación inicial (la primera que no sea about:blank, y al host virtual); toda
        // la demás se cancela: enlaces, meta refresh, redirecciones.
        let started = Arc::new(AtomicBool::new(false));
        let started_nav = Arc::clone(&started);
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                if uri.eq_ignore_ascii_case("about:blank") {
                    return Ok(());
                }
                if !is_page_navigation(&uri) || started_nav.swap(true, Ordering::SeqCst) {
                    args.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut token,
        )
        .map_err(err)?;

        // Ningún marco (iframe, object, embed) carga nada salvo contenido en línea.
        core.add_FrameNavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let lower = take_pwstr(uri).to_ascii_lowercase();
                if !(lower.starts_with("about:")
                    || lower.starts_with("data:")
                    || lower.starts_with("blob:"))
                {
                    args.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut token,
        )
        .map_err(err)?;

        let reported = Arc::new(AtomicBool::new(false));
        let tx = setup.tx.clone();
        core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                // Solo cuenta la primera finalización de la página pedida.
                if !started.load(Ordering::SeqCst) || reported.swap(true, Ordering::SeqCst) {
                    return Ok(());
                }
                let mut ok = BOOL(0);
                if let Some(a) = args {
                    a.IsSuccess(&mut ok)?;
                }
                let _ = tx.send(Event::Loaded(if ok.as_bool() {
                    Ok(())
                } else {
                    Err("no se pudo cargar la página".into())
                }));
                Ok(())
            })),
            &mut token,
        )
        .map_err(err)?;

        // Sin ventanas emergentes, descargas ni permisos.
        core.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    a.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )
        .map_err(err)?;
        core.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                }
                Ok(())
            })),
            &mut token,
        )
        .map_err(err)?;
        if let Ok(core4) = core.cast::<ICoreWebView2_4>() {
            core4
                .add_DownloadStarting(
                    &DownloadStartingEventHandler::create(Box::new(|_, args| {
                        if let Some(a) = args {
                            a.SetCancel(true)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(err)?;
        }

        // La carpeta del HTML como host virtual, solo lectura y sin acceso entre orígenes.
        let core3: ICoreWebView2_3 = core.cast().map_err(err)?;
        core3
            .SetVirtualHostNameToFolderMapping(
                &HSTRING::from(PRINT_HOST),
                &HSTRING::from(setup.folder.as_str()),
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
            )
            .map_err(err)?;
        core.Navigate(&HSTRING::from(setup.url.as_str()))
            .map_err(err)?;
    }
    Ok(())
}

/// Lanza `PrintToPdf` (A4, márgenes de 1 cm, con fondos, sin cabeceras ni pies).
///
/// # Safety
/// Llamar solo desde el hilo de la interfaz, con `core` y `env` vivos.
unsafe fn start_print(
    core: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    out: &Path,
    tx: Sender<Event>,
) -> Result<(), String> {
    let err = |e: windows::core::Error| e.to_string();
    unsafe {
        let env6: ICoreWebView2Environment6 = env.cast().map_err(err)?;
        let settings = env6.CreatePrintSettings().map_err(err)?;
        settings
            .SetOrientation(COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT)
            .map_err(err)?;
        settings.SetScaleFactor(1.0).map_err(err)?;
        settings.SetPageWidth(A4_WIDTH_IN).map_err(err)?;
        settings.SetPageHeight(A4_HEIGHT_IN).map_err(err)?;
        settings.SetMarginTop(MARGIN_IN).map_err(err)?;
        settings.SetMarginBottom(MARGIN_IN).map_err(err)?;
        settings.SetMarginLeft(MARGIN_IN).map_err(err)?;
        settings.SetMarginRight(MARGIN_IN).map_err(err)?;
        settings.SetShouldPrintBackgrounds(true).map_err(err)?;
        settings.SetShouldPrintSelectionOnly(false).map_err(err)?;
        settings.SetShouldPrintHeaderAndFooter(false).map_err(err)?;
        let core7: ICoreWebView2_7 = core.cast().map_err(err)?;
        let path = HSTRING::from(out.as_os_str());
        core7
            .PrintToPdf(
                &path,
                &settings,
                &PrintToPdfCompletedHandler::create(Box::new(move |result, ok| {
                    let _ = tx.send(Event::Printed(match result {
                        Ok(()) if ok => Ok(()),
                        Ok(()) => Err("WebView2 no pudo imprimir".into()),
                        Err(e) => Err(e.to_string()),
                    }));
                    Ok(())
                })),
            )
            .map_err(err)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_virtual_host_and_local_schemes_pass() {
        assert!(is_allowed_request("https://seraphin-print.invalid/a/b.css"));
        assert!(is_allowed_request("HTTPS://Seraphin-Print.invalid/x"));
        assert!(is_allowed_request("data:image/png;base64,AAAA"));
        assert!(is_allowed_request(
            "blob:https://seraphin-print.invalid/uuid"
        ));
        assert!(is_allowed_request("about:blank"));
        for bad in [
            "http://127.0.0.1:80/x.css",
            "https://example.com/",
            "http://seraphin-print.invalid/",
            "https://seraphin-print.invalid.evil.com/",
            "https://evil.com/seraphin-print.invalid/",
            "https://user@evil.com/@seraphin-print.invalid/",
            "https://seraphin-print.invalid/a%5Cb.css",
            "https://seraphin-print.invalid/a%5cb.css",
            "https://seraphin-print.invalid/a%2Fb.css",
            "https://seraphin-print.invalid/a%2fb.css",
            "https://seraphin-print.invalid/a%00.css",
            "https://seraphin-print.invalid/c:/x.css",
            "https://seraphin-print.invalid/x.html::$DATA",
            "file:///C:/Windows/win.ini",
            "ftp://x/y",
            "ws://127.0.0.1/",
            "http://ipc.localhost/cmd",
            "tauri://localhost/",
            "",
        ] {
            assert!(!is_allowed_request(bad), "{bad}");
        }
    }

    #[test]
    fn page_navigation_compares_host_not_the_exact_string() {
        assert!(is_page_navigation(
            "https://seraphin-print.invalid/a%20%7Bb%7D%20^c.html"
        ));
        assert!(is_page_navigation(
            "https://seraphin-print.invalid/a%20{b}%20^c.html"
        ));
        assert!(!is_page_navigation("https://evil.com/a.html"));
        assert!(!is_page_navigation("http://seraphin-print.invalid/a.html"));
        assert!(!is_page_navigation("data:text/html,x"));
    }

    #[test]
    fn page_url_encodes_the_name() {
        let u = page_url(Path::new("C:\\a b\\página #1.html")).unwrap();
        assert_eq!(u.host_str(), Some(PRINT_HOST));
        assert!(u.as_str().ends_with("p%C3%A1gina%20%231.html"), "{u}");
    }
}
