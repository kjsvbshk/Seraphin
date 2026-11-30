//! Protocolo `spdf://page/{doc_id}/{index}?w={px}` → PNG de la página.
//!
//! En Windows la interfaz pide `http://spdf.localhost/page/...` y el manejador la recibe
//! reescrita por wry como `spdf://localhost/page/...`; se aceptan ambas formas. El renderizado
//! ocurre en el hilo de PDFium (ver `pdf_actor`).

use crate::pdf_actor::{PdfHandle, RenderError};
use std::sync::atomic::{AtomicUsize, Ordering};
use tauri::http::Response;
use uuid::Uuid;

pub const MIN_WIDTH: u32 = 64;
pub const MAX_WIDTH: u32 = 4096;
/// Ancho cuando la URL no trae `w`.
const DEFAULT_WIDTH: u32 = 1000;

const PREFIXES: [&str; 4] = [
    "spdf://localhost/page/",
    "spdf://page/",
    "http://spdf.localhost/page/",
    "https://spdf.localhost/page/",
];

/// Respuesta ya resuelta, independiente de Tauri para poder probarla.
#[derive(Debug)]
pub struct PageResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

impl PageResponse {
    fn status(status: u16) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            body: Vec::new(),
        }
    }
}

impl PageResponse {
    /// Respuesta HTTP del protocolo. `no-store`: las páginas son contenido del documento del
    /// usuario y la caché del WebView las dejaría en disco (la app ya tiene su propia caché LRU
    /// en memoria).
    pub fn into_http(self) -> Response<Vec<u8>> {
        Response::builder()
            .status(self.status)
            .header("Content-Type", self.content_type)
            .header("Cache-Control", "no-store")
            .body(self.body)
            .unwrap_or_else(|_| Response::new(Vec::new()))
    }
}

/// Descompone la URL en `(doc_id, índice, ancho)`; el ancho se limita a `[64, 4096]`.
/// `None` si la URL está mal formada (no valida que `doc_id` sea un UUID).
pub fn parse_page_url(url: &str) -> Option<(&str, usize, u32)> {
    let rest = PREFIXES.iter().find_map(|p| url.strip_prefix(p))?;
    let rest = rest.split('#').next()?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (doc_id, index) = path.split_once('/')?;
    if doc_id.is_empty() || index.is_empty() || index.contains('/') {
        return None;
    }
    let index: usize = index.parse().ok()?;
    let width = match query.split('&').find_map(|kv| kv.strip_prefix("w=")) {
        // Solo dígitos; un número desbordado se satura y acaba limitado a MAX_WIDTH.
        Some(w) if !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()) => {
            w.parse::<u64>().unwrap_or(u64::MAX)
        }
        Some(_) => return None,
        None => u64::from(DEFAULT_WIDTH),
    };
    let width = width.clamp(u64::from(MIN_WIDTH), u64::from(MAX_WIDTH));
    Some((doc_id, index, u32::try_from(width).ok()?))
}

/// Páginas servidas con éxito (200); gancho de pruebas para comprobar que una ventana que no
/// es la principal nunca recibe páginas.
pub static PAGES_SERVED: AtomicUsize = AtomicUsize::new(0);
/// Peticiones rechazadas por venir de una ventana que no es `main`.
pub static PAGES_DENIED: AtomicUsize = AtomicUsize::new(0);

/// Única ventana con derecho a ver las páginas de los PDF abiertos.
pub const MAIN_LABEL: &str = "main";

/// Atiende una petición del webview `label`: solo `main` recibe páginas; cualquier otra ventana
/// (p. ej. la de impresión HTML, que carga contenido no confiable) recibe 403.
pub fn serve_for(label: &str, url: &str, pdf: Option<&PdfHandle>) -> PageResponse {
    if label != MAIN_LABEL {
        PAGES_DENIED.fetch_add(1, Ordering::SeqCst);
        return PageResponse::status(403);
    }
    let Some(pdf) = pdf else {
        return PageResponse::status(503);
    };
    let page = serve_page(url, pdf);
    if page.status == 200 {
        PAGES_SERVED.fetch_add(1, Ordering::SeqCst);
    }
    page
}

/// Manejador del esquema `spdf` (lo usan la app y las pruebas).
pub fn handle_spdf<R: tauri::Runtime>(
    ctx: tauri::UriSchemeContext<'_, R>,
    request: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
    pdf: Option<PdfHandle>,
) {
    let label = ctx.webview_label().to_owned();
    let url = request.uri().to_string();
    tauri::async_runtime::spawn_blocking(move || {
        responder.respond(serve_for(&label, &url, pdf.as_ref()).into_http());
    });
}

/// Atiende una petición: 200 PNG, 400 URL inválida o `doc_id` que no es UUID, 404 documento o
/// página inexistente, 500 fallo de renderizado.
pub fn serve_page(url: &str, pdf: &PdfHandle) -> PageResponse {
    let Some((doc_id, index, width)) = parse_page_url(url) else {
        return PageResponse::status(400);
    };
    if Uuid::parse_str(doc_id).is_err() {
        return PageResponse::status(400);
    }
    match pdf.render(doc_id, index, width) {
        Ok(png) => PageResponse {
            status: 200,
            content_type: "image/png",
            body: png.as_ref().clone(),
        },
        Err(RenderError::NotFound) => PageResponse::status(404),
        Err(RenderError::Failed(e)) => {
            tracing::warn!(code = ?e.code, "fallo al renderizar página");
            PageResponse::status(500)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_responses_are_never_cached_to_disk() {
        for status in [200, 400, 404, 500, 503] {
            let r = PageResponse {
                status,
                content_type: "image/png",
                body: vec![1, 2, 3],
            }
            .into_http();
            assert_eq!(r.status().as_u16(), status);
            assert_eq!(r.headers()["Cache-Control"], "no-store");
            assert_eq!(r.headers()["Content-Type"], "image/png");
            assert_eq!(r.body(), &vec![1, 2, 3]);
        }
    }

    #[test]
    fn only_the_main_window_gets_pages() {
        for label in ["print-0", "other", "", "Main", "main2"] {
            let r = serve_for(label, "http://spdf.localhost/page/abc/0", None);
            assert_eq!(r.status, 403, "{label}");
        }
        // `main` sin actor: no hay servicio (503), no un 403.
        assert_eq!(
            serve_for(MAIN_LABEL, "http://spdf.localhost/page/abc/0", None).status,
            503
        );
    }

    #[test]
    fn parses_page_url() {
        assert_eq!(
            parse_page_url("spdf://page/abc/3?w=900"),
            Some(("abc", 3, 900))
        );
        assert_eq!(
            parse_page_url("http://spdf.localhost/page/abc/3?w=900"),
            Some(("abc", 3, 900))
        );
        assert_eq!(
            parse_page_url("https://spdf.localhost/page/abc/0?w=64"),
            Some(("abc", 0, 64))
        );
        // Como la entrega WebView2 en Windows: wry deshace `http://spdf.` a `spdf://`.
        assert_eq!(
            parse_page_url("spdf://localhost/page/abc/2?w=900"),
            Some(("abc", 2, 900))
        );
    }

    #[test]
    fn clamps_width() {
        assert_eq!(
            parse_page_url("spdf://page/abc/3?w=1"),
            Some(("abc", 3, 64))
        );
        assert_eq!(
            parse_page_url("spdf://page/abc/3?w=99999"),
            Some(("abc", 3, 4096))
        );
        assert_eq!(
            parse_page_url("spdf://page/abc/3?x=1&w=500#f"),
            Some(("abc", 3, 500))
        );
        assert_eq!(parse_page_url("spdf://page/abc/3"), Some(("abc", 3, 1000)));
        assert_eq!(
            parse_page_url("spdf://page/abc/3?w=99999999999999999999999999"),
            Some(("abc", 3, 4096))
        );
    }

    #[test]
    fn malformed_is_none() {
        for u in [
            "",
            "spdf://page/",
            "spdf://page/abc",
            "spdf://page/abc/x?w=900",
            "spdf://page/abc/-1?w=900",
            "spdf://page//3?w=900",
            "spdf://page/abc/3/extra?w=900",
            "spdf://page/abc/3?w=zz",
            "spdf://other/abc/3?w=900",
            "http://evil.com/page/abc/3?w=900",
            "spdf://page/abc/3?w=-5",
        ] {
            assert_eq!(parse_page_url(u), None, "{u}");
        }
    }
}
