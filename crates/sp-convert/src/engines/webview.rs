//! Motor «navegador integrado»: HTML y EPUB → PDF imprimiendo con WebView2 (lo inyecta la app
//! mediante [`HtmlPrinter`]). Es el ÚNICO motor que convierte HTML: la ventana de impresión no
//! tiene red (ver `app/src-tauri/src/print_to_pdf.rs`).
//!
//! Qué se imprime:
//! - `.html`/`.htm`: el archivo original, en su sitio, para que las imágenes/CSS relativos de su
//!   carpeta funcionen (el impresor solo permite leer esa carpeta). Nunca se modifica.
//! - Contenido HTML con otra extensión (p. ej. un `.doc` que es HTML): una copia `entrada.html`
//!   en una carpeta temporal; no tiene recursos relativos (nada más que ella misma se carga).
//! - EPUB: se extrae en una carpeta temporal (con topes contra zip-slip y bombas de compresión),
//!   se concatenan los capítulos del `spine` en `libro.html` y se imprime ese archivo.

use crate::extract::{MAX_UNCOMPRESSED, resolve};
use crate::{Availability, ConversionEngine, ConvertRequest, EngineId, Format};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TempWorkspace, create_output};
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Imprime un archivo HTML local a PDF (A4, márgenes de 1 cm) sin acceso a la red. Debe respetar
/// `ctx` (cancelación y tiempo límite) y escribir en `out_pdf`.
pub trait HtmlPrinter: Send + Sync {
    fn print(&self, html_file: &Path, out_pdf: &Path, ctx: &JobCtx) -> SpResult<()>;

    /// Disponibilidad del impresor (p. ej. WebView2 instalado).
    fn probe(&self) -> Availability {
        Availability::Ready
    }
}

/// HTML y EPUB → PDF con el navegador integrado.
pub struct WebViewEngine {
    printer: Arc<dyn HtmlPrinter>,
}

impl WebViewEngine {
    pub fn new(printer: Arc<dyn HtmlPrinter>) -> Self {
        Self { printer }
    }
}

impl ConversionEngine for WebViewEngine {
    fn id(&self) -> EngineId {
        EngineId::WebView
    }

    fn supports(&self, from: Format, to: Format) -> bool {
        to == Format::Pdf && matches!(from, Format::Html | Format::Epub)
    }

    fn probe(&self) -> Availability {
        self.printer.probe()
    }

    fn convert(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>> {
        ctx.check()?;
        if !self.supports(req.from, req.to) {
            return Err(unsupported(
                "conversión no soportada por el navegador integrado",
            ));
        }
        let ws = TempWorkspace::new("sp-web")?;
        let html = match req.from {
            Format::Epub => {
                ctx.progress(0.1, "leyendo el EPUB");
                epub_to_html_ctx(&req.input, ws.path(), ctx)?
            }
            _ if is_html_extension(&req.input) && !is_broad_folder(&req.input) => req.input.clone(),
            _ => {
                let copy = ws.path().join("entrada.html");
                std::fs::copy(&req.input, &copy)?;
                copy
            }
        };
        ctx.check()?;
        ctx.progress(0.3, "imprimiendo la página");
        let produced = ws.path().join("salida.pdf");
        self.printer.print(&html, &produced, ctx)?;
        ctx.check()?;
        ctx.progress(0.9, "guardando");
        let (path, mut file) =
            create_output(&req.input, "-convertido", req.to.extension(), &req.output)?;
        let copied = File::open(&produced)
            .map_err(SpError::from)
            .and_then(|mut src| std::io::copy(&mut src, &mut file).map_err(SpError::from));
        if let Err(e) = copied {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        Ok(vec![path])
    }
}

/// Forma comparable de una ruta: canónica, sin prefijo `\?\`, minúsculas, sin `\` final.
fn norm(p: &Path) -> Option<String> {
    let c = std::fs::canonicalize(p).ok()?;
    let s = c.to_string_lossy().to_lowercase();
    let s = s.trim_start_matches(r"\\?\");
    // En Unix se usa también `\` como separador: `/a/b` queda `\a\b` (la lógica de abajo es una sola).
    #[cfg(not(windows))]
    let s = s.replace('/', "\\");
    Some(s.trim_end_matches('\\').to_owned())
}

/// ¿La carpeta del HTML es demasiado amplia para exponerla a la página (raíz de una unidad o
/// recurso compartido, o la carpeta del perfil del usuario)? Entonces se imprime una copia.
fn is_broad_folder(html: &Path) -> bool {
    let Some(dir) = html.parent() else {
        return true;
    };
    let Some(dir) = norm(dir) else { return true };
    #[cfg(windows)]
    const PROFILE_VAR: &str = "USERPROFILE";
    #[cfg(not(windows))]
    const PROFILE_VAR: &str = "HOME";
    let profile = std::env::var_os(PROFILE_VAR).and_then(|p| norm(Path::new(&p)));
    is_broad_norm(&dir, profile.as_deref())
}

/// Decisión sobre una ruta ya normalizada (ver [`norm`]) y el perfil del usuario normalizado.
fn is_broad_norm(dir: &str, profile: Option<&str>) -> bool {
    // Segmentos de la ruta normalizada: `c:\a\b` → [c:, a, b]; un recurso compartido queda como
    // `unc\servidor\recurso\a` → [unc, servidor, recurso, a].
    let segments: Vec<&str> = dir.split('\\').filter(|p| !p.is_empty()).collect();
    let fixed = if dir.starts_with("unc\\") { 3 } else { 1 };
    if segments.len() <= fixed {
        return true; // raíz de unidad o de recurso compartido (también los mapeados)
    }
    // El perfil del usuario y su carpeta madre (`C:\Users`).
    profile.is_some_and(|profile| {
        profile == dir
            || profile
                .rsplit_once('\\')
                .is_some_and(|(parent, _)| parent == dir)
    })
}

fn is_html_extension(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

fn unsupported(detail: &str) -> SpError {
    SpError::with_detail(ErrorCode::Unsupported, detail)
}

fn too_large() -> SpError {
    SpError::with_user_detail(ErrorCode::TooLarge, "EPUB demasiado grande")
}

fn damaged() -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, "EPUB dañado")
}

// ------------------------------------------------------------------------------------------
// EPUB
// ------------------------------------------------------------------------------------------

/// Máximo de un archivo XML de estructura (container.xml, OPF).
const MAX_XML: u64 = 16 * 1024 * 1024;
/// Máximo de `itemref` en el spine.
const MAX_SPINE: usize = 20_000;
/// Subcarpeta de `work` donde se extrae el EPUB.
const EXTRACT_DIR: &str = "epub";

/// Convierte un EPUB en un único `libro.html` dentro de `work`: lee `META-INF/container.xml` →
/// OPF → `spine` (en orden), concatena los `<body>` con salto de página entre capítulos y apunta
/// las imágenes/CSS a la copia extraída (`work/epub/…`). Nada se descarga: las URL remotas se
/// dejan tal cual y el impresor las bloquea.
pub fn epub_to_html(epub: &Path, work: &Path) -> SpResult<PathBuf> {
    build_book(epub, work, MAX_UNCOMPRESSED, None)
}

/// Como [`epub_to_html`], comprobando cancelación y tiempo límite de `ctx` durante el trabajo.
pub fn epub_to_html_ctx(epub: &Path, work: &Path, ctx: &JobCtx) -> SpResult<PathBuf> {
    build_book(epub, work, MAX_UNCOMPRESSED, Some(ctx))
}

/// Como [`epub_to_html`] con un tope propio para el HTML concatenado (pruebas).
#[doc(hidden)]
pub fn epub_to_html_limited(epub: &Path, work: &Path, max_html: u64) -> SpResult<PathBuf> {
    build_book(epub, work, max_html, None)
}

fn build_book(epub: &Path, work: &Path, max_html: u64, ctx: Option<&JobCtx>) -> SpResult<PathBuf> {
    let check = || ctx.map_or(Ok(()), JobCtx::check);
    let root = work.join(EXTRACT_DIR);
    extract(epub, &root, ctx)?;

    let container = read_xml(&root.join("META-INF").join("container.xml"))?;
    let opf_rel = {
        let doc = parse_xml(&container)?;
        doc.descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "rootfile")
            .and_then(|n| n.attribute("full-path"))
            .map(|p| decode_href(p).0)
            .ok_or_else(damaged)?
    };
    let opf_path = resolve(&[], &opf_rel).ok_or_else(damaged)?;
    let opf_text = read_xml(&root.join(opf_path.join("/")))?;
    let opf = parse_xml(&opf_text)?;
    let opf_dir = &opf_path[..opf_path.len() - 1];

    let manifest: std::collections::HashMap<&str, &str> = opf
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "item")
        .filter_map(|n| Some((n.attribute("id")?, n.attribute("href")?)))
        .collect();
    let mut chapters: Vec<Vec<String>> = Vec::new();
    let mut seen_chapters: HashSet<Vec<String>> = HashSet::new();
    let mut itemrefs = 0usize;
    for node in opf
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "itemref")
    {
        itemrefs += 1;
        if itemrefs > MAX_SPINE {
            return Err(damaged());
        }
        if itemrefs.is_multiple_of(1024) {
            check()?;
        }
        let Some(href) = node.attribute("idref").and_then(|id| manifest.get(id)) else {
            continue;
        };
        // Un `itemref` repetido no vuelve a leer ni a copiar el capítulo.
        if let Some(path) = resolve(opf_dir, &decode_href(href).0)
            && seen_chapters.insert(path.clone())
        {
            chapters.push(path);
        }
    }
    if chapters.is_empty() {
        return Err(damaged());
    }

    let mut links: Vec<String> = Vec::new();
    let mut seen_links: HashSet<String> = HashSet::new();
    let mut styles: Vec<String> = Vec::new();
    let mut bodies: Vec<String> = Vec::new();
    let mut total = 0u64;
    for chapter in &chapters {
        check()?;
        let mut bytes = Vec::new();
        File::open(root.join(chapter.join("/")))
            .and_then(|f| f.take(MAX_UNCOMPRESSED + 1).read_to_end(&mut bytes))
            .map_err(|_| damaged())?;
        let text = String::from_utf8_lossy(&bytes);
        let dir = &chapter[..chapter.len() - 1];
        let (head, body) = split_document(&text);
        collect_head(head, dir, &mut links, &mut seen_links, &mut styles);
        let body = rewrite_urls(body, dir);
        // Tope del HTML concatenado (la reescritura de rutas puede alargar el texto).
        total += body.len() as u64;
        if total > max_html {
            return Err(too_large());
        }
        bodies.push(body);
    }

    let mut html = String::from(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>libro</title>\n\
         <style>img,svg,video{max-width:100%;height:auto}</style>\n",
    );
    for l in links.iter().chain(&styles) {
        html.push_str(l);
        html.push('\n');
    }
    html.push_str("</head><body>\n");
    for (i, body) in bodies.iter().enumerate() {
        if i == 0 {
            html.push_str("<section>\n");
        } else {
            html.push_str("<section style=\"break-before:page\">\n");
        }
        html.push_str(body);
        html.push_str("\n</section>\n");
    }
    html.push_str("</body></html>\n");
    let out = work.join("libro.html");
    std::fs::write(&out, html)?;
    Ok(out)
}

/// Extrae el ZIP en `root` rechazando rutas peligrosas y archivos desproporcionados.
fn extract(epub: &Path, root: &Path, ctx: Option<&JobCtx>) -> SpResult<()> {
    crate::extract::extract_zip(epub, root, "EPUB", false, ctx).map(|_| ())
}

fn read_xml(path: &Path) -> SpResult<String> {
    let mut buf = Vec::new();
    File::open(path)
        .map_err(|_| damaged())?
        .take(MAX_XML)
        .read_to_end(&mut buf)
        .map_err(|_| damaged())?;
    let text = String::from_utf8_lossy(&buf);
    strip_doctype(text.trim_start_matches('\u{feff}'))
}

/// Analiza un XML de estructura (container.xml, OPF) sin DTD (ver `strip_doctype`):
/// `roxmltree` expande sin límite las referencias a entidades (bomba de expansión).
fn parse_xml(text: &str) -> SpResult<roxmltree::Document<'_>> {
    roxmltree::Document::parse(text).map_err(|_| damaged())
}

/// Quita el `<!DOCTYPE …>` simple y rechaza los que declaran entidades o subconjunto interno.
fn strip_doctype(text: &str) -> SpResult<String> {
    if find_ci(text, "<!entity", 0).is_some() {
        return Err(damaged());
    }
    let Some(start) = find_ci(text, "<!doctype", 0) else {
        return Ok(text.to_owned());
    };
    let rest = &text[start..];
    let end = rest.find('>').ok_or_else(damaged)?;
    // Con subconjunto interno (`[ … ]`) el primer `>` queda dentro de los corchetes.
    if rest[..end].contains('[') {
        return Err(damaged());
    }
    Ok(format!("{}{}", &text[..start], &rest[end + 1..]))
}

/// Decodifica `%XX` de un href y separa `?consulta`/`#fragmento` (que se devuelven aparte,
/// sin decodificar).
fn decode_href(href: &str) -> (String, &str) {
    let cut = href.find(['?', '#']).unwrap_or(href.len());
    let (path, suffix) = href.split_at(cut);
    let b = path.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    (String::from_utf8_lossy(&out).into_owned(), suffix)
}

// --- Manipulación superficial de HTML/XHTML (sin analizador completo) ---

/// Posición del primer `needle` (minúsculas ASCII) en `hay` sin distinguir mayúsculas.
fn find_ci(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    (from..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

/// Separa un documento (X)HTML en `(cabecera, interior del <body>)`. Sin `<body>`, todo es cuerpo.
fn split_document(doc: &str) -> (&str, &str) {
    let Some(start) = find_ci(doc, "<body", 0) else {
        return ("", doc);
    };
    let head = &doc[..start];
    let after = tag_end(doc.as_bytes(), start);
    let end = doc
        .rfind("</body")
        .or_else(|| doc.rfind("</BODY"))
        .filter(|e| *e >= after)
        .unwrap_or(doc.len());
    (head, &doc[after..end])
}

/// Índice justo después del `>` que cierra la etiqueta que empieza en `start` (respetando
/// comillas); `len` si no cierra.
fn tag_end(b: &[u8], start: usize) -> usize {
    let mut quote: Option<u8> = None;
    for (i, &c) in b.iter().enumerate().skip(start + 1) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(c),
            (None, b'>') => return i + 1,
            _ => {}
        }
    }
    b.len()
}

/// Recoge de la cabecera de un capítulo sus hojas de estilo (`<link rel=stylesheet>`, con la ruta
/// ya reescrita) y bloques `<style>`.
fn collect_head(
    head: &str,
    dir: &[String],
    links: &mut Vec<String>,
    seen_links: &mut HashSet<String>,
    styles: &mut Vec<String>,
) {
    let b = head.as_bytes();
    let mut i = 0;
    while let Some(off) = head[i..].find('<') {
        let start = i + off;
        let end = tag_end(b, start);
        let tag = &head[start..end];
        let name = tag_name(tag);
        if name == "link"
            && attr_value(tag, "rel").is_some_and(|r| r.to_ascii_lowercase().contains("stylesheet"))
        {
            let rewritten = rewrite_tag(tag, dir);
            if seen_links.insert(rewritten.clone()) {
                links.push(rewritten);
            }
            i = end;
        } else if name == "style" {
            let close = find_ci(head, "</style", end).unwrap_or(head.len());
            let close_end = head[close..]
                .find('>')
                .map_or(head.len(), |p| close + p + 1);
            styles.push(head[start..close_end].to_owned());
            i = close_end;
        } else {
            i = end.max(start + 1);
        }
        if i >= head.len() {
            break;
        }
    }
}

/// Nombre de la etiqueta (minúsculas) de un texto que empieza por `<`.
fn tag_name(tag: &str) -> String {
    tag[1..]
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '/' && *c != '>')
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Un atributo de una etiqueta: (inicio y fin del valor en la etiqueta, nombre en minúsculas).
struct Attr {
    name: String,
    value: std::ops::Range<usize>,
}

fn attributes(tag: &str) -> Vec<Attr> {
    let b = tag.as_bytes();
    let mut i = 1;
    // Salta el nombre.
    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' && b[i] != b'/' {
        i += 1;
    }
    let mut out = Vec::new();
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let s = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        if i == s {
            i += 1;
            continue;
        }
        let name = tag[s..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let (vs, ve);
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                vs = i + 1;
                i = vs;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                ve = i;
                i += 1;
            } else {
                vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                ve = i;
            }
            out.push(Attr {
                name,
                value: vs..ve.min(tag.len()),
            });
        }
    }
    out
}

fn attr_value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    attributes(tag)
        .into_iter()
        .find(|a| a.name == name)
        .map(|a| &tag[a.value])
}

/// Atributos con una URL de recurso (siempre) o `href` solo en etiquetas de recurso.
fn is_resource_attr(tag: &str, attr: &str) -> bool {
    match attr {
        "src" | "poster" | "xlink:href" | "data" => true,
        "href" => matches!(tag_name(tag).as_str(), "link" | "image" | "use"),
        _ => false,
    }
}

/// Reescribe las rutas relativas de una etiqueta para que apunten a la copia extraída.
fn rewrite_tag(tag: &str, dir: &[String]) -> String {
    let mut edits: Vec<(std::ops::Range<usize>, String)> = attributes(tag)
        .into_iter()
        .filter(|a| is_resource_attr(tag, &a.name))
        .filter_map(|a| {
            let new = localize(&tag[a.value.clone()], dir)?;
            Some((a.value, new))
        })
        .collect();
    edits.sort_by_key(|(r, _)| r.start);
    let mut out = String::with_capacity(tag.len() + 16);
    let mut last = 0;
    for (range, new) in edits {
        out.push_str(&tag[last..range.start]);
        out.push_str(&new);
        last = range.end;
    }
    out.push_str(&tag[last..]);
    out
}

/// Nueva URL de un recurso relativo; `None` si hay que dejarla igual (ancla, esquema, `//`).
fn localize(value: &str, dir: &[String]) -> Option<String> {
    let v = value.trim();
    if v.is_empty() || v.starts_with('#') || v.starts_with("//") || v.starts_with('\\') {
        return None;
    }
    let scheme_end = v.find(':');
    if scheme_end.is_some_and(|e| {
        v[..e]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    }) {
        return None;
    }
    let cut = v.find(['?', '#']).unwrap_or(v.len());
    let (path, suffix) = v.split_at(cut);
    // Fuera de la raíz del EPUB: se neutraliza.
    let Some(parts) = resolve(dir, path) else {
        return Some(String::new());
    };
    Some(format!("{EXTRACT_DIR}/{}{suffix}", parts.join("/")))
}

/// Reescribe todas las URL de recurso relativas del cuerpo de un capítulo.
fn rewrite_urls(body: &str, dir: &[String]) -> String {
    let b = body.as_bytes();
    let mut out = String::with_capacity(body.len() + 256);
    let mut i = 0;
    while i < body.len() {
        let Some(off) = body[i..].find('<') else {
            out.push_str(&body[i..]);
            break;
        };
        let start = i + off;
        out.push_str(&body[i..start]);
        let is_tag = b.get(start + 1).is_some_and(|c| c.is_ascii_alphabetic());
        if is_tag {
            let end = tag_end(b, start);
            out.push_str(&rewrite_tag(&body[start..end], dir));
            i = end;
        } else {
            out.push('<');
            i = start + 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::is_broad_norm;

    #[test]
    fn broad_folders() {
        let me = Some("c:\\users\\ana");
        for broad in [
            "c:",
            "c:\\users",
            "c:\\users\\ana",
            "unc\\servidor\\recurso",
            "unc\\servidor",
        ] {
            assert!(is_broad_norm(broad, me), "{broad}");
        }
        for fine in [
            "c:\\users\\ana\\documentos",
            "c:\\web",
            "unc\\servidor\\recurso\\sitio",
            "d:\\datos\\html",
        ] {
            assert!(!is_broad_norm(fine, me), "{fine}");
        }
    }
}
