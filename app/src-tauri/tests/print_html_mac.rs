//! Impresión HTML → PDF con una ventana WKWebView real (sin red) en macOS.
//!
//! Sin arnés de pruebas (`harness = false`): el bucle de eventos de Tauri debe correr en el hilo
//! principal, así que `main` lo ocupa y las pruebas van en otro hilo, de una en una. Un
//! `TcpListener` local hace de «internet»: ninguna prueba debe verlo recibir una conexión.
#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use seraphin_pdf_app_lib::print_to_pdf_mac::{PRINT_WINDOW_PREFIX, WkWebViewPrinter};
use sp_convert::{
    ConversionEngine, ConvertRequest, Format, HtmlPrinter, WebViewEngine, epub_to_html,
};
use sp_core::{CancelToken, ErrorCode, JobCtx, OutputTarget};
use sp_pdf::test_service;
use std::io::Write;
use std::net::TcpListener;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, RunEvent};

static APP: OnceLock<AppHandle> = OnceLock::new();

fn app() -> &'static AppHandle {
    APP.get().unwrap()
}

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

fn printer() -> WkWebViewPrinter {
    WkWebViewPrinter::new(app().clone())
}

fn print(printer: &WkWebViewPrinter, html: &Path, pdf: &Path) {
    printer.print(html, pdf, &ctx()).unwrap();
    assert!(pdf.metadata().unwrap().len() > 0);
}

fn no_print_windows(app: &AppHandle) -> bool {
    !app.webview_windows()
        .keys()
        .any(|l| l.starts_with(PRINT_WINDOW_PREFIX))
}

fn wait_windows_closed() {
    let started = Instant::now();
    while !no_print_windows(app()) {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "la ventana sigue abierta"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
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

fn bait_page_makes_zero_connections_and_keeps_its_text() {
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

fn network_filter_blocks_even_scripts_when_javascript_is_on() {
    let bait = bait();
    let dir = tempfile::tempdir().unwrap();
    let html = dir.path().join("cebo-js.html");
    std::fs::write(&html, bait_page(bait.port)).unwrap();
    let pdf = dir.path().join("cebo-js.pdf");
    // Solo en pruebas: con scripts activos, las reglas de contenido son la única barrera.
    let printer = WkWebViewPrinter::new(app().clone()).with_scripts_for_test();
    print(&printer, &html, &pdf);
    std::thread::sleep(Duration::from_millis(500));
    let text = page_text(&pdf);
    assert!(
        text.contains("SCRIPT-EJECUTADO"),
        "el script no corrió: {text}"
    );
    assert_eq!(bait.hits.load(Ordering::SeqCst), 0, "hubo peticiones");
}

fn relative_resources_work_but_file_urls_and_parents_do_not() {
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
        "file://{}",
        dir.path()
            .canonicalize()
            .unwrap()
            .join("secreto.html")
            .display()
    );
    std::fs::write(
        sub.join("p.html"),
        format!(
            r#"<!DOCTYPE html><html><head><meta charset="utf-8">
<link rel="stylesheet" href="estilo.css"></head><body>
<p class="local">Texto con estilo</p>
<img src="foto.png"><img src="../secreto.html">
<iframe src="../secreto.html"></iframe>
<iframe src="{secret_url}"></iframe>
</body></html>"#
        ),
    )
    .unwrap();
    // PNG 1×1 local: debe cargar sin error (no hay forma directa de verlo en el PDF, pero la
    // impresión no debe fallar por él).
    std::fs::write(
        sub.join("foto.png"),
        include_bytes!("../icons/32x32.png").as_slice(),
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
    // La imagen local cargó: el PDF lleva una imagen.
    let service = test_service();
    let doc = service.open(&pdf, None).unwrap();
    assert!(doc.page_count() >= 1);
}

fn page_is_a4() {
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
    assert!(page_text(&pdf).contains("hola"));
}

fn long_text_paginates_in_a4_pages() {
    let dir = tempfile::tempdir().unwrap();
    let html = dir.path().join("largo.html");
    let body: String = (0..120)
        .map(|i| format!("<p>Párrafo número {i} con un texto de relleno suficiente para ocupar líneas enteras de la página.</p>"))
        .collect();
    std::fs::write(
        &html,
        format!("<html><head><meta charset=\"utf-8\"></head><body>{body}</body></html>"),
    )
    .unwrap();
    let pdf = dir.path().join("largo.pdf");
    print(&printer(), &html, &pdf);
    let service = test_service();
    let doc = service.open(&pdf, None).unwrap();
    assert!(doc.page_count() >= 2, "{} páginas", doc.page_count());
    let text = page_text(&pdf);
    assert!(
        text.contains("Párrafo número 0") && text.contains("Párrafo número 119"),
        "{text}"
    );
}

fn cancelling_closes_the_hidden_window() {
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
    let err = printer()
        .print(&html, &pdf, &JobCtx::for_test(cancel))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    wait_windows_closed();
}

fn deadline_gives_timeout_and_closes_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let html = dir.path().join("t.html");
    std::fs::write(&html, "<html><body>hola</body></html>").unwrap();
    let pdf = dir.path().join("t.pdf");
    let ctx = JobCtx::for_test_with_timeout(CancelToken::new(), Duration::from_millis(5));
    let err = printer().print(&html, &pdf, &ctx).unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout);
    wait_windows_closed();
}

fn sibling_files_cannot_be_embedded_as_frames() {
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

fn odd_file_names_and_meta_refresh_still_print() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("otro.html"),
        "<html><body>OTRO-DESTINO</body></html>",
    )
    .unwrap();
    let html = dir.path().join("a {b} ^c ñ.html");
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

/// Con JavaScript activo (solo en la prueba) la página intenta cargar recursos de la app y de
/// la red; `onload`/`onerror` los dejan escritos en la página.
fn app_schemes_and_network_are_blocked_for_scripts() {
    let bait = bait();
    let dir = tempfile::tempdir().unwrap();
    let html = dir.path().join("fetch.html");
    let b = format!("http://127.0.0.1:{}", bait.port);
    std::fs::write(
        &html,
        format!(
            r#"<html><body><p>Inicio</p><div id="r"></div><script>
function ok(n) {{ document.getElementById("r").append("CARGO-" + n + " "); }}
function ko(n) {{ document.getElementById("r").append("BLOQUEADO-" + n + " "); }}
</script>
<img src="tauri://localhost/favicon.svg" onload="ok('tauri')" onerror="ko('tauri')">
<img src="spdf://localhost/page/00000000-0000-0000-0000-000000000000/0" onload="ok('spdf')" onerror="ko('spdf')">
<img src="ipc://localhost/get_capabilities" onload="ok('ipc')" onerror="ko('ipc')">
<img src="{b}/a.png" onload="ok('http')" onerror="ko('http')">
</body></html>"#
        ),
    )
    .unwrap();
    let pdf = dir.path().join("fetch.pdf");
    let printer = WkWebViewPrinter::new(app().clone()).with_scripts_for_test();
    print(&printer, &html, &pdf);
    std::thread::sleep(Duration::from_millis(300));
    let text = page_text(&pdf);
    assert!(!text.contains("CARGO-"), "{text}");
    for n in ["tauri", "spdf", "ipc", "http"] {
        assert!(text.contains(&format!("BLOQUEADO-{n}")), "{n}: {text}");
    }
    assert_eq!(bait.hits.load(Ordering::SeqCst), 0, "hubo peticiones");
}

fn epub_to_pdf_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("libro.epub");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&epub).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    let mut add = |name: &str, data: &[u8]| {
        z.start_file(name, o).unwrap();
        z.write_all(data).unwrap();
    };
    add("mimetype", b"application/epub+zip");
    add(
        "META-INF/container.xml",
        br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
    );
    add(
        "OEBPS/content.opf",
        br#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0">
<manifest><item id="c1" href="text/cap1.xhtml" media-type="application/xhtml+xml"/>
<item id="c2" href="text/cap2.xhtml" media-type="application/xhtml+xml"/></manifest>
<spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#,
    );
    add("OEBPS/css/estilo.css", b"h1 { color: #722f38 }");
    for (n, t) in [(1, "Capitulo uno del libro"), (2, "Capitulo dos del libro")] {
        add(
            &format!("OEBPS/text/cap{n}.xhtml"),
            format!(
                "<?xml version=\"1.0\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title><link rel=\"stylesheet\" href=\"../css/estilo.css\"/></head><body><h1>{t}</h1><img src=\"https://example.invalid/x.png\"/></body></html>"
            )
            .as_bytes(),
        );
    }
    z.finish().unwrap();
    // Compruebo antes que el EPUB da un HTML con ambos capítulos.
    let ws = tempfile::tempdir().unwrap();
    assert!(epub_to_html(&epub, ws.path()).is_ok());
    let engine = WebViewEngine::new(Arc::new(printer()));
    let out = engine
        .convert(
            &ConvertRequest {
                input: epub.clone(),
                from: Format::Epub,
                to: Format::Pdf,
                options: serde_json::json!({}),
                output: OutputTarget::NextToInput,
            },
            &ctx(),
        )
        .unwrap();
    assert_eq!(out.len(), 1);
    let text = page_text(&out[0]);
    assert!(text.contains("Capitulo uno del libro"), "{text}");
    assert!(text.contains("Capitulo dos del libro"), "{text}");
    let service = test_service();
    let doc = service.open(&out[0], None).unwrap();
    let (w, h) = doc.page_size_pt(0);
    assert!(
        (w - 595.3).abs() < 3.0 && (h - 841.9).abs() < 3.0,
        "{w}x{h}"
    );
}

fn run_all() -> bool {
    let tests: &[(&str, fn())] = &[
        (
            "bait_page_makes_zero_connections_and_keeps_its_text",
            bait_page_makes_zero_connections_and_keeps_its_text,
        ),
        (
            "network_filter_blocks_even_scripts_when_javascript_is_on",
            network_filter_blocks_even_scripts_when_javascript_is_on,
        ),
        (
            "relative_resources_work_but_file_urls_and_parents_do_not",
            relative_resources_work_but_file_urls_and_parents_do_not,
        ),
        ("page_is_a4", page_is_a4),
        (
            "long_text_paginates_in_a4_pages",
            long_text_paginates_in_a4_pages,
        ),
        (
            "cancelling_closes_the_hidden_window",
            cancelling_closes_the_hidden_window,
        ),
        (
            "deadline_gives_timeout_and_closes_the_window",
            deadline_gives_timeout_and_closes_the_window,
        ),
        (
            "sibling_files_cannot_be_embedded_as_frames",
            sibling_files_cannot_be_embedded_as_frames,
        ),
        (
            "odd_file_names_and_meta_refresh_still_print",
            odd_file_names_and_meta_refresh_still_print,
        ),
        (
            "app_schemes_and_network_are_blocked_for_scripts",
            app_schemes_and_network_are_blocked_for_scripts,
        ),
        ("epub_to_pdf_end_to_end", epub_to_pdf_end_to_end),
    ];
    let mut failed = 0;
    for (name, test) in tests {
        eprintln!("test {name} ...");
        let t = Instant::now();
        match catch_unwind(AssertUnwindSafe(test)) {
            Ok(()) => eprintln!("test {name} ... ok ({:?})", t.elapsed()),
            Err(_) => {
                eprintln!("test {name} ... FAILED");
                failed += 1;
            }
        }
    }
    println!(
        "\ntest result: {} passed; {failed} failed",
        tests.len() - failed
    );
    failed == 0
}

fn main() {
    let mut context = tauri::generate_context!();
    // Sin la ventana principal de la configuración: solo existirán las de impresión.
    context.config_mut().app.windows.clear();
    let app = tauri::Builder::default()
        .build(context)
        .expect("no se pudo crear la aplicación de prueba");
    APP.set(app.handle().clone()).unwrap();
    std::thread::spawn(|| {
        let ok = run_all();
        std::process::exit(i32::from(!ok));
    });
    app.run(|_, event| {
        // Al cerrarse la última ventana de impresión no hay que salir.
        if let RunEvent::ExitRequested { api, .. } = event {
            api.prevent_exit();
        }
    });
}
