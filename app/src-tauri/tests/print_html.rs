//! Impresión HTML → PDF con una ventana WebView2 real (sin red).
//!
//! Estas pruebas levantan la aplicación Tauri con un bucle de eventos propio en un hilo
//! (`any_thread`, solo Windows) y sin ventanas de configuración: la única ventana que existe es
//! la oculta de impresión. Un `TcpListener` local hace de «internet»: ninguna prueba debe verlo
//! recibir una sola conexión. La primera ejecución puede tardar unos segundos (arranque de
//! WebView2).
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use seraphin_pdf_app_lib::pdf_actor::PdfHandle;
use seraphin_pdf_app_lib::print_to_pdf::{PRINT_WINDOW_PREFIX, WebView2Printer};
use seraphin_pdf_app_lib::protocol::{self, PAGES_SERVED};
use sp_convert::HtmlPrinter;
use sp_core::{CancelToken, ErrorCode, JobCtx};
use sp_pdf::test_service;
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, RunEvent};

/// Las pruebas comparten la aplicación y miran las ventanas abiertas: se ejecutan de una en una.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn app() -> &'static AppHandle {
    static APP: OnceLock<AppHandle> = OnceLock::new();
    APP.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut context = tauri::generate_context!();
            // Sin la ventana principal de la configuración: solo existirán las de impresión.
            context.config_mut().app.windows.clear();
            let app = tauri::Builder::default()
                .any_thread()
                // El mismo manejador `spdf` que la aplicación, con un PDF realmente abierto.
                .register_asynchronous_uri_scheme_protocol("spdf", |ctx, req, responder| {
                    protocol::handle_spdf(ctx, req, responder, Some(test_pdf().clone()));
                })
                .build(context)
                .expect("no se pudo crear la aplicación de prueba");
            tx.send(app.handle().clone()).unwrap();
            app.run(|_, event| {
                // Al cerrarse la última ventana de impresión no hay que salir.
                if let RunEvent::ExitRequested { api, .. } = event {
                    api.prevent_exit();
                }
            });
        });
        rx.recv_timeout(Duration::from_secs(60)).unwrap()
    })
}

fn test_pdf() -> &'static PdfHandle {
    static PDF: OnceLock<PdfHandle> = OnceLock::new();
    PDF.get_or_init(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/pdfium/bin");
        PdfHandle::spawn(&dir).unwrap()
    })
}

/// «Internet» local: cuenta las conexiones TCP que recibe.
struct Bait {
    port: u16,
    hits: Arc<AtomicUsize>,
}

fn bait() -> Bait {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            if conn.is_ok() {
                counter.fetch_add(1, Ordering::SeqCst);
            }
        }
    });
    // Control positivo: el cebo cuenta una conexión real (si no, un 0 no probaría nada).
    std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let started = Instant::now();
    while hits.load(Ordering::SeqCst) == 0 {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "el cebo no cuenta"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    hits.store(0, Ordering::SeqCst);
    Bait { port, hits }
}

fn page_text(pdf: &Path) -> String {
    let service = test_service();
    let doc = service.open(pdf, None).unwrap();
    (0..doc.page_count())
        .map(|i| doc.page_text(i).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

fn printer() -> WebView2Printer {
    WebView2Printer::new(app().clone())
}

fn print(printer: &WebView2Printer, html: &Path, pdf: &Path) {
    printer.print(html, pdf, &ctx()).unwrap();
    assert!(pdf.metadata().unwrap().len() > 0);
}

/// Página con todos los vectores de petición remota que se nos ocurren.
fn bait_page(port: u16) -> String {
    let b = format!("http://127.0.0.1:{port}");
    format!(
        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><title>cebo</title>
<link rel="stylesheet" href="{b}/x.css">
<link rel="preconnect" href="{b}"><link rel="dns-prefetch" href="{b}">
<link rel="prefetch" href="{b}/pf"><link rel="preload" as="image" href="{b}/pl.png">
<link rel="icon" href="{b}/favicon.ico">
<link rel="stylesheet" href="http://seraphin-bait.test:{port}/host.css">
<style>@font-face {{ font-family: Bait; src: url({b}/f.woff2); }} p {{ font-family: Bait; }}
.s {{ background-image: image-set(url({b}/is1.png) 1x, url({b}/is2.png) 2x); }}</style>
<style>@import url("{b}/import.css"); body {{ background: url({b}/bg.png) }}</style>
<script src="{b}/x.js"></script>
</head><body>
<h1>Texto de prueba Seraphin</h1>
<img src="{b}/img.png"><img src="https://127.0.0.1:{port}/img2.png">
<iframe src="{b}/frame.html"></iframe>
<embed src="{b}/e.swf"><object data="{b}/o.pdf"></object>
<video poster="{b}/p.png" src="{b}/v.mp4"></video>
<form action="{b}/post" method="post"><input name=a></form>
<a href="{b}/enlace" ping="{b}/ping">enlace</a>
<svg width="10" height="10"><use href="{b}/sprite.svg#a"/><image href="{b}/svgimg.png"/></svg>
<div class="s">x</div><p>fuente</p>
<img src="http://seraphin-bait.test:{port}/host.png">
<meta http-equiv="refresh" content="0;url={b}/refresh">
<script>
  fetch("{b}/fetch");
  var x = new XMLHttpRequest(); x.open("GET", "{b}/xhr"); x.send();
  new Image().src = "{b}/dyn.png";
  try {{ new WebSocket("ws://127.0.0.1:{port}/ws"); }} catch (e) {{}}
  navigator.sendBeacon && navigator.sendBeacon("{b}/beacon", "x");
  document.body.insertAdjacentHTML("beforeend", "<p>SCRIPT-EJECUTADO</p>");
</script>
</body></html>"#
    )
}

#[test]
fn bait_page_makes_zero_connections_and_keeps_its_text() {
    let _serial = serial();
    let bait = bait();
    let dir = tempfile::tempdir().unwrap();
    let html = dir.path().join("cebo.html");
    std::fs::write(&html, bait_page(bait.port)).unwrap();
    let pdf = dir.path().join("cebo.pdf");
    print(&printer(), &html, &pdf);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(bait.hits.load(Ordering::SeqCst), 0, "hubo peticiones");
    let text = page_text(&pdf);
    assert!(text.contains("Texto de prueba Seraphin"), "{text}");
    // Con JavaScript desactivado el script inline no se ejecuta.
    assert!(!text.contains("SCRIPT-EJECUTADO"), "{text}");
}

#[test]
fn network_filter_blocks_even_scripts_when_javascript_is_on() {
    let _serial = serial();
    let bait = bait();
    let dir = tempfile::tempdir().unwrap();
    let html = dir.path().join("cebo-js.html");
    std::fs::write(&html, bait_page(bait.port)).unwrap();
    let pdf = dir.path().join("cebo-js.pdf");
    // Solo en pruebas: con scripts activos, el filtro de red es la única barrera.
    let printer = WebView2Printer::new(app().clone()).with_scripts_for_test();
    print(&printer, &html, &pdf);
    std::thread::sleep(Duration::from_millis(500));
    let text = page_text(&pdf);
    assert!(
        text.contains("SCRIPT-EJECUTADO"),
        "el script no corrió: {text}"
    );
    assert_eq!(bait.hits.load(Ordering::SeqCst), 0, "hubo peticiones");
}

#[test]
fn relative_resources_work_but_file_urls_and_parents_do_not() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("pagina");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(
        dir.path().join("secreto.html"),
        "<html><body>CONTENIDO-SECRETO</body></html>",
    )
    .unwrap();
    std::fs::write(
        sub.join("estilo.css"),
        "p.local::after { content: \" CSS-LOCAL-OK\"; }",
    )
    .unwrap();
    let secret_url = format!(
        "file:///{}",
        dir.path()
            .join("secreto.html")
            .to_string_lossy()
            .replace('\\', "/")
    );
    std::fs::write(
        sub.join("p.html"),
        format!(
            r#"<!DOCTYPE html><html><head><meta charset="utf-8">
<link rel="stylesheet" href="estilo.css"></head><body>
<p class="local">Texto con estilo</p>
<iframe src="../secreto.html"></iframe>
<iframe src="{secret_url}"></iframe>
</body></html>"#
        ),
    )
    .unwrap();
    let pdf = dir.path().join("p.pdf");
    print(&printer(), &sub.join("p.html"), &pdf);
    let text = page_text(&pdf);
    assert!(text.contains("Texto con estilo"), "{text}");
    assert!(
        text.contains("CSS-LOCAL-OK"),
        "el CSS relativo no cargó: {text}"
    );
    assert!(!text.contains("CONTENIDO-SECRETO"), "{text}");
}

#[test]
fn page_is_a4_with_one_centimetre_margins() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let html = dir.path().join("a4.html");
    std::fs::write(&html, "<html><body><p>hola</p></body></html>").unwrap();
    let pdf = dir.path().join("a4.pdf");
    print(&printer(), &html, &pdf);
    let service = test_service();
    let doc = service.open(&pdf, None).unwrap();
    let (w, h) = doc.page_size_pt(0);
    // A4 = 595,3 × 841,9 pt.
    assert!(
        (w - 595.3).abs() < 3.0 && (h - 841.9).abs() < 3.0,
        "{w}x{h}"
    );
}

#[test]
fn cancelling_closes_the_hidden_window() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let html = dir.path().join("c.html");
    std::fs::write(&html, "<html><body><p>hola</p></body></html>").unwrap();
    let pdf = dir.path().join("c.pdf");
    let cancel = CancelToken::new();
    let c = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(10));
        c.cancel();
    });
    let p = printer();
    let err = p.print(&html, &pdf, &JobCtx::for_test(cancel)).unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    let started = Instant::now();
    while app()
        .webview_windows()
        .keys()
        .any(|l| l.starts_with(PRINT_WINDOW_PREFIX))
    {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "la ventana sigue abierta"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Abre en el actor de pruebas un PDF real (impreso desde una página sencilla); devuelve su id.
fn open_doc(dir: &Path) -> String {
    let html = dir.join("doc.html");
    std::fs::write(
        &html,
        "<html><body><p>Documento privado abierto</p></body></html>",
    )
    .unwrap();
    let pdf = dir.join("doc.pdf");
    print(&printer(), &html, &pdf);
    test_pdf().open(&pdf, None).unwrap().doc_id
}

#[test]
fn app_custom_schemes_do_not_answer_inside_print_windows() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let doc_id = open_doc(dir.path());
    // Control positivo: el mismo manejador sí sirve la página a la ventana `main`.
    let url = format!("http://spdf.localhost/page/{doc_id}/0?w=800");
    let before = PAGES_SERVED.load(Ordering::SeqCst);
    assert_eq!(
        protocol::serve_for("main", &url, Some(test_pdf())).status,
        200
    );
    assert_eq!(PAGES_SERVED.load(Ordering::SeqCst), before + 1);
    let before = PAGES_SERVED.load(Ordering::SeqCst);

    // Un recurso de texto de la interfaz empaquetada: no debe llegar al PDF.
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dist/assets");
    let css = std::fs::read_dir(&assets)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .find(|n| n.ends_with(".css"))
        .expect("falta un .css en dist/assets");
    let css_text = std::fs::read_to_string(assets.join(&css)).unwrap();
    let marker: String = css_text
        .split_whitespace()
        .collect::<String>()
        .chars()
        .take(30)
        .collect();

    let html = dir.path().join("esquemas.html");
    std::fs::write(
        &html,
        format!(
            r#"<!DOCTYPE html><html><body><p>Texto visible</p>
<iframe src="{url}"></iframe><img src="{url}">
<iframe src="https://spdf.localhost/page/{doc_id}/0?w=800"></iframe>
<iframe src="spdf://page/{doc_id}/0?w=800"></iframe>
<iframe src="http://tauri.localhost/assets/{css}"></iframe>
<iframe src="http://tauri.localhost/index.html"></iframe>
<img src="http://tauri.localhost/favicon.svg">
<iframe src="http://ipc.localhost/get_capabilities"></iframe>
<img src="http://ipc.localhost/get_capabilities">
</body></html>"#
        ),
    )
    .unwrap();
    let pdf = dir.path().join("esquemas.pdf");
    print(&printer(), &html, &pdf);
    let text: String = page_text(&pdf).split_whitespace().collect();
    assert!(text.contains("Textovisible"), "{text}");
    assert!(
        !text.contains(&marker),
        "el CSS de tauri.localhost llegó al PDF"
    );
    assert_eq!(
        PAGES_SERVED.load(Ordering::SeqCst),
        before,
        "se sirvió una página"
    );
}

/// La URL que usa la interfaz, pedida por un webview de verdad: WebView2 la entrega al
/// manejador reescrita (`spdf://localhost/page/…`), y así hay que entenderla. La ventana lleva
/// los argumentos de navegador de `tauri.conf.json` (proxy inexistente incluido): no deben impedir
/// que las páginas carguen.
#[test]
fn the_main_window_webview_loads_page_images() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let doc_id = open_doc(dir.path());
    let blank = tauri::WebviewUrl::External("about:blank".parse().unwrap());
    let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let args = conf["app"]["windows"][0]["additionalBrowserArgs"]
        .as_str()
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(app(), protocol::MAIN_LABEL, blank)
        .visible(false)
        .additional_browser_args(args)
        // Perfil propio: nunca el de la aplicación instalada (que puede estar abierta).
        .data_directory(dir.path().join("perfil"))
        .build()
        .unwrap();
    let before = PAGES_SERVED.load(Ordering::SeqCst);
    let script = format!(
        "const i = new Image(); i.src = 'http://spdf.localhost/page/{doc_id}/0?w=200';          document.body?.append(i);"
    );
    let started = Instant::now();
    // Se repite: la ventana puede no haber terminado de crearse al primer intento.
    while PAGES_SERVED.load(Ordering::SeqCst) == before
        && started.elapsed() < Duration::from_secs(30)
    {
        window.eval(script.as_str()).unwrap();
        std::thread::sleep(Duration::from_millis(500));
    }
    let served = PAGES_SERVED.load(Ordering::SeqCst);
    window.destroy().unwrap();
    assert!(served > before, "el webview no recibió la página");
}

#[test]
fn sibling_files_cannot_be_embedded_as_frames() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("hermano.html"),
        "<html><body>CONTENIDO-HERMANO</body></html>",
    )
    .unwrap();
    std::fs::write(dir.path().join("hermano.txt"), "TEXTO-HERMANO").unwrap();
    let html = dir.path().join("p.html");
    std::fs::write(
        &html,
        r#"<html><body><p>Principal</p><iframe src="hermano.html"></iframe>
<object data="hermano.html"></object><embed src="hermano.html"><iframe src="hermano.txt"></iframe>
<iframe srcdoc="<p>EN-LINEA</p>"></iframe></body></html>"#,
    )
    .unwrap();
    let pdf = dir.path().join("p.pdf");
    print(&printer(), &html, &pdf);
    let text = page_text(&pdf);
    assert!(text.contains("Principal"), "{text}");
    assert!(
        !text.contains("CONTENIDO-HERMANO") && !text.contains("TEXTO-HERMANO"),
        "{text}"
    );
}

#[test]
fn odd_file_names_and_meta_refresh_still_print() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("otro.html"),
        "<html><body>OTRO-DESTINO</body></html>",
    )
    .unwrap();
    let html = dir.path().join("a {b} ^c.html");
    std::fs::write(
        &html,
        r#"<html><head><meta http-equiv="refresh" content="0;url=otro.html"></head>
<body><p>Pagina original</p></body></html>"#,
    )
    .unwrap();
    let pdf = dir.path().join("o.pdf");
    print(&printer(), &html, &pdf);
    let text = page_text(&pdf);
    assert!(text.contains("Pagina original"), "{text}");
    assert!(!text.contains("OTRO-DESTINO"), "{text}");
}

#[test]
fn deadline_gives_timeout_and_closes_the_window() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let html = dir.path().join("t.html");
    std::fs::write(&html, "<html><body>hola</body></html>").unwrap();
    let pdf = dir.path().join("t.pdf");
    let ctx = JobCtx::for_test_with_timeout(CancelToken::new(), Duration::from_millis(5));
    let err = printer().print(&html, &pdf, &ctx).unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout);
    let started = Instant::now();
    while app()
        .webview_windows()
        .keys()
        .any(|l| l.starts_with(PRINT_WINDOW_PREFIX))
    {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "la ventana sigue abierta"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn app_assets_are_not_readable_by_scripts_in_print_windows() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dist/assets");
    let css = std::fs::read_dir(&assets)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .find(|n| n.ends_with(".css"))
        .expect("falta un .css en dist/assets");
    let html = dir.path().join("fetch.html");
    // Con JavaScript activo (solo en la prueba) la página intenta cargar recursos de la app;
    // `onload`/`onerror` retrasan el evento `load` y quedan escritos en la página.
    std::fs::write(
        &html,
        format!(
            r#"<html><body><p>Inicio</p><div id="r"></div><script>
function ok(n) {{ document.getElementById("r").append("CARGO-" + n + " "); }}
function ko(n) {{ document.getElementById("r").append("BLOQUEADO-" + n + " "); }}
</script>
<link rel="stylesheet" href="http://tauri.localhost/assets/{css}" onload="ok('css')" onerror="ko('css')">
<img src="http://tauri.localhost/favicon.svg" onload="ok('svg')" onerror="ko('svg')">
<img src="http://spdf.localhost/page/00000000-0000-0000-0000-000000000000/0" onload="ok('spdf')" onerror="ko('spdf')">
</body></html>"#
        ),
    )
    .unwrap();
    let pdf = dir.path().join("fetch.pdf");
    let printer = WebView2Printer::new(app().clone()).with_scripts_for_test();
    print(&printer, &html, &pdf);
    let text = page_text(&pdf);
    // Nunca un 200 con contenido: o 403 vacío del filtro o fallo de red.
    assert!(!text.contains("CARGO-"), "{text}");
    // La prueba no es vacía: los tres intentos terminaron y quedaron registrados como bloqueados.
    for n in ["css", "svg", "spdf"] {
        assert!(text.contains(&format!("BLOQUEADO-{n}")), "{n}: {text}");
    }
}
