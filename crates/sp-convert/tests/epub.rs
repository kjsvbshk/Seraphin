#![allow(clippy::unwrap_used)]

use sp_convert::epub_to_html;
use sp_core::ErrorCode;
use std::io::Write;
use std::path::Path;

/// PNG de 1×1 píxel.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xFF, 0xFF, 0x3F,
    0x00, 0x05, 0xFE, 0x02, 0xFE, 0xA7, 0x35, 0x81, 0x84, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn chapter(title: &str, extra: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><!DOCTYPE html><html xmlns=\"http://www.w3.org/1999/xhtml\">\
         <head><title>{title}</title><link rel=\"stylesheet\" href=\"../css/estilo.css\"/></head>\
         <body><h1>{title}</h1>{extra}</body></html>"
    )
}

/// EPUB mínimo: el spine va en orden distinto al del manifiesto y las imágenes están en otra
/// carpeta (rutas relativas con «..» y espacios codificados).
fn write_epub(path: &Path, container: bool) {
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    let mut add = |name: &str, data: &[u8]| {
        z.start_file(name, o).unwrap();
        z.write_all(data).unwrap();
    };
    add("mimetype", b"application/epub+zip");
    if container {
        add(
            "META-INF/container.xml",
            br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        );
    }
    add(
        "OEBPS/content.opf",
        br#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0">
<manifest>
<item id="c3" href="text/cap3.xhtml" media-type="application/xhtml+xml"/>
<item id="c1" href="text/cap1.xhtml" media-type="application/xhtml+xml"/>
<item id="c2" href="text/cap2.xhtml" media-type="application/xhtml+xml"/>
<item id="img" href="img/foto%20uno.png" media-type="image/png"/>
</manifest>
<spine><itemref idref="c1"/><itemref idref="c2"/><itemref idref="c3"/></spine></package>"#,
    );
    add("OEBPS/css/estilo.css", b"body{font-family:serif}");
    add("OEBPS/img/foto uno.png", PNG);
    add(
        "OEBPS/text/cap1.xhtml",
        chapter(
            "Capítulo uno",
            "<p><img src=\"../img/foto%20uno.png\" alt=\"f\"/></p>",
        )
        .as_bytes(),
    );
    add(
        "OEBPS/text/cap2.xhtml",
        chapter(
            "Capítulo dos",
            "<img src=\"https://ejemplo.invalid/x.png\"/><img src=\"../../../secreto.png\"/>",
        )
        .as_bytes(),
    );
    add(
        "OEBPS/text/cap3.xhtml",
        chapter("Capítulo tres", "").as_bytes(),
    );
    z.finish().unwrap();
}

fn attr_values(html: &str, attr: &str) -> Vec<String> {
    let pat = format!("{attr}=\"");
    html.match_indices(&pat)
        .map(|(i, _)| {
            let rest = &html[i + pat.len()..];
            rest[..rest.find('"').unwrap()].to_owned()
        })
        .collect()
}

#[test]
fn chapters_follow_spine_order_and_images_exist() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("muestra.epub");
    write_epub(&epub, true);
    let work = dir.path().join("work");
    std::fs::create_dir(&work).unwrap();

    let out = epub_to_html(&epub, &work).unwrap();
    assert_eq!(out, work.join("libro.html"));
    let html = std::fs::read_to_string(&out).unwrap();
    let (a, b, c) = (
        html.find("Capítulo uno").unwrap(),
        html.find("Capítulo dos").unwrap(),
        html.find("Capítulo tres").unwrap(),
    );
    assert!(a < b && b < c, "orden del spine");
    assert_eq!(html.matches("break-before:page").count(), 2);

    let srcs = attr_values(&html, "src");
    let local: Vec<_> = srcs.iter().filter(|s| !s.starts_with("http")).collect();
    // La imagen local apunta a un archivo que existe; la que se sale de la raíz queda vacía.
    let existing: Vec<_> = local.iter().filter(|s| !s.is_empty()).collect();
    assert_eq!(existing.len(), 1, "{srcs:?}");
    let decoded = existing[0].replace("%20", " ");
    assert!(work.join(&decoded).is_file(), "{decoded}");
    assert!(
        local.iter().any(|s| s.is_empty()),
        "ruta fuera de la raíz neutralizada"
    );
    // La hoja de estilo también apunta a la copia extraída (una sola vez).
    let hrefs = attr_values(&html, "href");
    assert_eq!(hrefs.len(), 1, "{hrefs:?}");
    assert!(work.join(&hrefs[0]).is_file());
}

#[test]
fn missing_container_is_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("roto.epub");
    write_epub(&epub, false);
    let err = epub_to_html(&epub, dir.path()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert_eq!(err.detail.as_deref(), Some("EPUB dañado"));
}

#[test]
fn not_a_zip_is_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("x.epub");
    std::fs::write(&epub, b"no soy un zip").unwrap();
    let err = epub_to_html(&epub, dir.path()).unwrap_err();
    assert_eq!(err.detail.as_deref(), Some("EPUB dañado"));
}

#[test]
fn zip_slip_is_rejected_and_nothing_escapes() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("slip.epub");
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(&epub).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("../../evil.txt", o).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
    }
    let work = dir.path().join("a").join("b");
    std::fs::create_dir_all(&work).unwrap();
    let err = epub_to_html(&epub, &work).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(!dir.path().join("evil.txt").exists());
    assert!(!dir.path().join("a").join("evil.txt").exists());
}

#[test]
fn archive_bomb_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("bomba.epub");
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(&epub).unwrap());
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        z.start_file("relleno.bin", o).unwrap();
        let block = vec![0u8; 1 << 20];
        for _ in 0..520 {
            z.write_all(&block).unwrap();
        }
        z.finish().unwrap();
    }
    let work = dir.path().join("w");
    std::fs::create_dir(&work).unwrap();
    let err = epub_to_html(&epub, &work).unwrap_err();
    assert_eq!(err.code, ErrorCode::TooLarge);
}

/// EPUB mínimo con el OPF y el capítulo a medida.
fn epub_with(path: &Path, opf: &str, chapter_body: &[u8]) {
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    let mut add = |name: &str, data: &[u8]| {
        z.start_file(name, o).unwrap();
        z.write_all(data).unwrap();
    };
    add(
        "META-INF/container.xml",
        br#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#,
    );
    add("c.opf", opf.as_bytes());
    add("cap.xhtml", chapter_body);
    z.finish().unwrap();
}

const OPF_HEAD: &str = r#"<package xmlns="http://www.idpf.org/2007/opf"><manifest><item id="a" href="cap.xhtml"/><item id="b" href="falta.xhtml"/></manifest>"#;

#[test]
fn entity_expansion_bomb_is_rejected_quickly() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("e.epub");
    // 1 MB de entidad referenciada 300 veces: sin tope serían 300 MB.
    let big = "A".repeat(1 << 20);
    let refs = "&x;".repeat(300);
    let opf = format!(
        "<?xml version=\"1.0\"?><!DOCTYPE package [<!ENTITY x \"{big}\">]>{OPF_HEAD}<spine><itemref idref=\"a\"/></spine><meta>{refs}</meta></package>"
    );
    epub_with(&epub, &opf, b"<html><body>x</body></html>");
    let t = std::time::Instant::now();
    let err = epub_to_html(&epub, dir.path()).unwrap_err();
    assert_eq!(err.detail.as_deref(), Some("EPUB dañado"));
    assert!(t.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn doctype_with_internal_subset_is_rejected_but_plain_doctype_is_fine() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("a.epub");
    let opf = format!(
        "<!DOCTYPE package [<!ELEMENT p ANY>]>{OPF_HEAD}<spine><itemref idref=\"a\"/></spine></package>"
    );
    epub_with(&bad, &opf, b"<html><body>x</body></html>");
    let err = epub_to_html(&bad, dir.path()).unwrap_err();
    assert_eq!(err.detail.as_deref(), Some("EPUB dañado"));

    let ok = dir.path().join("b.epub");
    let opf = format!(
        "<!DOCTYPE package PUBLIC \"-//x//EN\" \"x.dtd\">{OPF_HEAD}<spine><itemref idref=\"a\"/></spine></package>"
    );
    epub_with(&ok, &opf, b"<html><body>Hola</body></html>");
    let work = dir.path().join("w");
    std::fs::create_dir(&work).unwrap();
    let out = epub_to_html(&ok, &work).unwrap();
    assert!(std::fs::read_to_string(out).unwrap().contains("Hola"));
}

#[test]
fn repeated_itemrefs_copy_the_chapter_once() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("r.epub");
    let refs = "<itemref idref=\"a\"/>".repeat(15_000);
    let opf = format!("{OPF_HEAD}<spine>{refs}</spine></package>");
    epub_with(&epub, &opf, b"<html><body>UNICO</body></html>");
    let work = dir.path().join("w");
    std::fs::create_dir(&work).unwrap();
    let html = std::fs::read_to_string(epub_to_html(&epub, &work).unwrap()).unwrap();
    assert_eq!(html.matches("UNICO").count(), 1);
}

#[test]
fn concatenated_html_is_capped() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("c.epub");
    let opf = format!("{OPF_HEAD}<spine><itemref idref=\"a\"/></spine></package>");
    epub_with(
        &epub,
        &opf,
        "<html><body>0123456789</body></html>".as_bytes(),
    );
    let work = dir.path().join("w");
    std::fs::create_dir(&work).unwrap();
    let err = sp_convert::epub_to_html_limited(&epub, &work, 5).unwrap_err();
    assert_eq!(err.code, ErrorCode::TooLarge);
}

#[test]
fn missing_spine_chapter_is_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("m.epub");
    let opf =
        format!("{OPF_HEAD}<spine><itemref idref=\"a\"/><itemref idref=\"b\"/></spine></package>");
    epub_with(&epub, &opf, b"<html><body>x</body></html>");
    let err = epub_to_html(&epub, dir.path()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert_eq!(err.detail.as_deref(), Some("EPUB dañado"));
}

#[test]
fn huge_distinct_spine_is_capped_fast() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("grande.epub");
    let n = 250_000;
    let items: String = (0..n)
        .map(|i| format!("<item id=\"i{i}\" href=\"c{i}\"/>"))
        .collect();
    let refs: String = (0..n)
        .map(|i| format!("<itemref idref=\"i{i}\"/>"))
        .collect();
    let opf = format!(
        "<package xmlns=\"http://www.idpf.org/2007/opf\"><manifest>{items}</manifest><spine>{refs}</spine></package>"
    );
    epub_with(&epub, &opf, b"<html><body>x</body></html>");
    let work = dir.path().join("w");
    std::fs::create_dir(&work).unwrap();
    let t = std::time::Instant::now();
    let err = epub_to_html(&epub, &work).unwrap_err();
    assert_eq!(err.detail.as_deref(), Some("EPUB dañado"));
    assert!(
        t.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        t.elapsed()
    );
}

#[test]
fn cancelled_context_stops_epub_conversion() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("c.epub");
    let refs = "<itemref idref=\"a\"/>".repeat(5000);
    let opf = format!("{OPF_HEAD}<spine>{refs}</spine></package>");
    epub_with(&epub, &opf, b"<html><body>x</body></html>");
    let work = dir.path().join("w");
    std::fs::create_dir(&work).unwrap();
    let cancel = sp_core::CancelToken::new();
    cancel.cancel();
    let ctx = sp_core::JobCtx::for_test(cancel);
    let err = sp_convert::epub_to_html_ctx(&epub, &work, &ctx).unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
}
