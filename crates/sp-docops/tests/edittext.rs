//! Editar el texto que ya trae el PDF: el párrafo viejo no está en la copia y el nuevo sí.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use common::{encrypt, exec, listing, name, output, pdfium, read, spec, try_read, write};
use serde_json::json;
use sp_core::ErrorCode;
use sp_docops::DocOp;

fn op(value: serde_json::Value) -> DocOp {
    serde_json::from_value(value).unwrap()
}

/// La caja de «pagina<n>» en las páginas de `common::write` (14 pt, línea base a 50 del borde).
fn edit(page: u32, text: &str) -> serde_json::Value {
    json!({
        "page": page, "at": {"x": 15, "y": 36, "w": 140, "h": 20},
        "text": text, "glyphs": 7, "size": 14, "color": "#000000",
        "family": "sans", "line_height": 17, "baseline": 14
    })
}

fn edit_text(edits: Vec<serde_json::Value>) -> DocOp {
    op(json!({"op": "edit_text", "edits": edits}))
}

fn detail(err: &sp_core::SpError) -> &str {
    err.detail.as_deref().unwrap_or_default()
}

fn bytes_have(path: &std::path::Path, needle: &str) -> bool {
    let doc = lopdf::Document::load(path).unwrap();
    doc.page_iter()
        .any(|page| String::from_utf8_lossy(&doc.get_page_content(page)).contains(needle))
}

#[test]
fn the_old_paragraph_is_not_in_the_copy_and_the_new_one_is() {
    let q = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = write(&dir.path().join("contrato.pdf"), &spec(2));

    let done = exec(
        &q,
        &edit_text(vec![edit(1, "duracion de 60 dias")]),
        &input,
        None,
    )
    .unwrap();

    let out = output(&done);
    assert_eq!(name(out), "contrato-editado.pdf");
    let seen = read(out, None);
    assert_eq!(seen.text, ["duracion de 60 dias", "pagina2"]);
    // No queda tapado: no está.
    assert!(!bytes_have(out, "pagina1"));
    assert!(
        done.notices.iter().any(|n| n.contains("letra estándar")),
        "{:?}",
        done.notices
    );
    assert!(
        !done
            .notices
            .iter()
            .any(|n| n.contains("ocupa más") || n.contains("etiquetas")),
        "{:?}",
        done.notices
    );
    // El original, intacto.
    assert_eq!(read(&input, None).text, ["pagina1", "pagina2"]);
}

#[test]
fn a_long_text_breaks_into_lines_inside_the_box_and_an_empty_one_just_removes() {
    let q = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = write(&dir.path().join("a.pdf"), &spec(2));
    let long = "uno dos tres cuatro cinco seis siete ocho nueve diez once doce";

    let done = exec(
        &q,
        &edit_text(vec![edit(1, long), edit(2, "")]),
        &input,
        None,
    )
    .unwrap();

    let out = output(&done);
    let doc = pdfium().open(out, None).unwrap();
    let glyphs = doc.page_glyphs(0).unwrap();
    // Varias líneas, todas dentro del ancho de la caja (15 a 155).
    let mut baselines: Vec<i32> = glyphs.iter().map(|g| g.baseline.round() as i32).collect();
    baselines.dedup();
    assert!(baselines.len() >= 3, "{baselines:?}");
    assert_eq!(baselines[0], 50);
    assert_eq!(baselines[1], 67);
    assert!(
        glyphs
            .iter()
            .all(|g| g.bbox.x0 >= 14.5 && g.bbox.x1 <= 156.0)
    );
    let seen = read(out, None);
    assert!(
        seen.text[0]
            .replace(['\r', '\n'], " ")
            .contains("once doce"),
        "{seen:?}"
    );
    assert_eq!(seen.text[1], "");
    // Ocupa más que el original: se avisa.
    assert!(
        done.notices.iter().any(|n| n.contains("ocupa más")),
        "{:?}",
        done.notices
    );
}

#[test]
fn an_encrypted_pdf_keeps_its_protection() {
    let q = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let plain = write(&dir.path().join("plano.pdf"), &spec(1));
    let input = encrypt(&q, &plain, "cifrado.pdf", "abre", "manda", &[]);

    let refused = exec(&q, &edit_text(vec![edit(1, "nuevo")]), &input, None).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Password);
    let done = exec(&q, &edit_text(vec![edit(1, "nuevo")]), &input, Some("abre")).unwrap();

    let out = output(&done);
    assert!(try_read(out, None).is_none());
    let seen = read(out, Some("abre"));
    assert!(seen.encrypted);
    assert_eq!(seen.text, ["nuevo"]);
}

#[test]
fn what_cannot_be_edited_leaves_no_copy() {
    let q = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = write(&dir.path().join("a.pdf"), &spec(1));
    let before = listing(dir.path());
    let fails = |edits: Vec<serde_json::Value>| {
        let err = exec(&q, &edit_text(edits), &input, None).unwrap_err();
        assert_eq!(listing(dir.path()), before);
        err
    };

    // Una letra que la fuente no tiene.
    let err = fails(vec![edit(1, "hola 😀")]);
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(detail(&err).contains('😀'), "{}", detail(&err));
    // Una caja sin texto debajo.
    let mut empty = edit(1, "nuevo");
    empty["at"] = json!({"x": 15, "y": 200, "w": 140, "h": 20});
    let err = fails(vec![empty]);
    assert!(
        detail(&err).contains("Tapar y reescribir"),
        "{}",
        detail(&err)
    );
    // Una caja que corta el texto por la mitad.
    let mut half = edit(1, "nuevo");
    half["at"] = json!({"x": 15, "y": 36, "w": 25, "h": 20});
    let err = fails(vec![half]);
    assert!(
        detail(&err).contains("ha cambiado desde que se eligió"),
        "{}",
        detail(&err)
    );
    // En la caja hay otras letras que las que se enseñaron.
    let mut other = edit(1, "nuevo");
    other["glyphs"] = json!(6);
    let err = fails(vec![other]);
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(detail(&err).contains("ha cambiado"), "{}", detail(&err));
    // Una página que no existe.
    assert_eq!(fails(vec![edit(3, "nuevo")]).code, ErrorCode::Unsupported);
    assert_eq!(fails(vec![]).code, ErrorCode::Unsupported);
}

#[test]
fn it_goes_in_one_copy_with_the_rest() {
    let q = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = write(&dir.path().join("a.pdf"), &spec(2));
    // Las páginas cambian de orden: el párrafo editado es el de la página 1 de la copia.
    let plan = op(json!({
        "op": "compose",
        "pages": [{"source": 0, "page": 2}, {"source": 0, "page": 1}],
        "steps": [
            {"op": "edit_text", "edits": [edit(1, "segunda cambiada")]},
            {"op": "edit", "items": [{"page": 2, "element": {
                "type": "text", "at": {"x": 20, "y": 100, "w": 100, "h": 30},
                "text": "SELLO", "size": 20, "color": "#000000"}}]}
        ]
    }));

    let done = exec(&q, &plan, &input, None).unwrap();

    let seen = read(output(&done), None);
    assert_eq!(seen.text[0], "segunda cambiada");
    assert!(
        seen.text[1].contains("pagina1") && seen.text[1].contains("SELLO"),
        "{seen:?}"
    );
}

/// Una página de 300×300 con Courier (`/F1`, 6 pt por letra a cuerpo 10) y el contenido dado.
fn raw_pdf(path: &std::path::Path, content: &str, tagged: bool) -> std::path::PathBuf {
    use lopdf::{Dictionary, Document, Object, Stream, dictionary};
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier",
    });
    let body = doc.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => body,
        "MediaBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    });
    let pages = dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => pages_id };
    if tagged {
        let tree = doc.add_object(dictionary! { "Type" => "StructTreeRoot" });
        catalog.set("StructTreeRoot", tree);
        catalog.set("MarkInfo", dictionary! { "Marked" => true });
    }
    let catalog = doc.add_object(catalog);
    doc.trailer.set("Root", catalog);
    doc.save(path).unwrap();
    path.to_path_buf()
}

#[test]
fn text_beyond_the_box_is_never_lost() {
    let q = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    // Un solo objeto de 20 a 140: las 17 letras del párrafo y, pegado, un importe.
    let input = raw_pdf(
        &dir.path().join("a.pdf"),
        "BT /F1 10 Tf 20 250 Td (ABCDEFGHIJKLMNOPQ  Z) Tj ET",
        false,
    );
    let before = listing(dir.path());
    let only_letters = json!({
        "page": 1, "at": {"x": 18, "y": 40, "w": 112, "h": 14},
        "text": "otro", "glyphs": 17, "size": 10, "color": "#000000", "family": "mono"
    });

    let err = exec(&q, &edit_text(vec![only_letters]), &input, None).unwrap_err();

    assert!(
        detail(&err).contains("cambiaba algo más"),
        "{}",
        detail(&err)
    );
    assert_eq!(listing(dir.path()), before);
}

#[test]
fn a_tagged_pdf_says_its_tags_no_longer_match() {
    let q = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = raw_pdf(
        &dir.path().join("a.pdf"),
        "BT /F1 10 Tf 20 250 Td (ABCDEFG) Tj ET",
        true,
    );
    let one = json!({
        "page": 1, "at": {"x": 18, "y": 40, "w": 60, "h": 14},
        "text": "otro", "glyphs": 7, "size": 10, "color": "#000000", "family": "mono"
    });

    let done = exec(&q, &edit_text(vec![one]), &input, None).unwrap();

    let about_tags: Vec<_> = done
        .notices
        .iter()
        .filter(|n| n.contains("etiquetas"))
        .collect();
    assert_eq!(about_tags.len(), 1, "{:?}", done.notices);
    assert!(about_tags[0].contains("pueden conservar el anterior"));
}

/// Los párrafos que la interfaz ofrecería de la primera página, como ediciones que dejan el
/// mismo texto.
fn offered(input: &std::path::Path, most: usize) -> Vec<serde_json::Value> {
    let glyphs = pdfium().open(input, None).unwrap().page_glyphs(0).unwrap();
    sp_reflow::editable_text(&glyphs)
        .blocks
        .iter()
        .take(most)
        .map(|b| {
            json!({
                "page": 1, "at": {"x": b.x, "y": b.y, "w": b.w, "h": b.h},
                "text": "Texto nuevo", "glyphs": b.glyphs, "size": b.size, "color": b.color,
                "family": b.family, "bold": b.bold, "italic": b.italic,
                "line_height": b.line_height, "baseline": b.baseline
            })
        })
        .collect()
}

#[test]
fn real_documents_can_be_edited_one_paragraph_at_a_time() {
    let q = qpdf_or_skip!();
    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/pdfa");
    let mut tried = 0;
    let mut edited = 0;
    for file in ["edge.pdf", "externo-2b.pdf", "externo-2u.pdf"] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join(file);
        std::fs::copy(fixtures.join(file), &input).unwrap();
        for one in offered(&input, 6) {
            tried += 1;
            match exec(&q, &edit_text(vec![one]), &input, None) {
                Ok(done) => {
                    edited += 1;
                    let seen = read(output(&done), None);
                    assert!(seen.text[0].contains("Texto nuevo"), "{file}");
                    std::fs::remove_file(output(&done)).unwrap();
                }
                // Lo que no se puede editar se rechaza diciendo la salida, nunca a medias.
                Err(err) => assert!(
                    detail(&err).contains("Tapar y reescribir")
                        || detail(&err).contains("solo cae en parte"),
                    "{file}: {}",
                    detail(&err)
                ),
            }
        }
    }
    eprintln!("editados {edited} de {tried}");
    assert!(tried >= 6, "{tried}");
    // La mayoría de los párrafos de un documento normal se pueden editar.
    assert!(edited * 2 > tried, "editados {edited} de {tried}");
}
