//! Lo que aplanar no puede perder ni sacar a la luz: adjuntos y multimedia, lo oculto, los
//! comentarios, XFA y la firma.
#![allow(clippy::unwrap_used)]

#[macro_use]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use sp_core::{ErrorCode, JobOutcome};
use sp_docops::DocOp;
use sp_organize::Qpdf;

/// Añade cosas a un PDF ya escrito.
fn amend(path: &Path, change: impl FnOnce(&mut Document, ObjectId)) {
    let mut doc = Document::load(path).unwrap();
    let page = doc.get_pages()[&1];
    change(&mut doc, page);
    doc.save(path).unwrap();
}

fn catalog(doc: &mut Document) -> &mut Dictionary {
    let id = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    doc.get_dictionary_mut(id).unwrap()
}

fn add_annotation(doc: &mut Document, page: ObjectId, annotation: Dictionary) {
    let id = doc.add_object(annotation);
    let page = doc.get_dictionary_mut(page).unwrap();
    if !page.has(b"Annots") {
        page.set("Annots", Vec::<Object>::new());
    }
    page.get_mut(b"Annots")
        .unwrap()
        .as_array_mut()
        .unwrap()
        .push(id.into());
}

/// Un cuadrado negro que llena la anotación.
fn black(doc: &mut Document) -> ObjectId {
    doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 20.into(), 20.into()],
            "Resources" => dictionary! {},
        },
        b"0 g 0 0 20 20 re f".to_vec(),
    ))
}

/// Una anotación de 20×20 en la columna `column`, a 200 puntos de altura, con apariencia negra.
fn boxed(subtype: &str, name: &str, column: i64, appearance: ObjectId) -> Dictionary {
    let left = 20 + 30 * column;
    dictionary! {
        "Type" => "Annot", "Subtype" => subtype, "T" => Object::string_literal(name),
        "Rect" => vec![left.into(), 200.into(), (left + 20).into(), 220.into()],
        "AP" => dictionary! { "N" => appearance },
    }
}

/// `true` si se ve negro en el centro de la columna (página de 300×300 a 300 px).
fn painted(path: &Path, password: Option<&str>, column: u32) -> bool {
    let image = pdfium()
        .open(path, password)
        .unwrap()
        .render_page(0, 300)
        .unwrap();
    image.get_pixel(30 + 30 * column, 90).0[0] < 100
}

/// Copia solo con el contenido de la primera página.
fn without_annotations(path: &Path) -> PathBuf {
    let copy = path.with_file_name("sin-anotaciones.pdf");
    fs::copy(path, &copy).unwrap();
    amend(&copy, |doc, page| {
        doc.get_dictionary_mut(page).unwrap().remove(b"Annots");
    });
    copy
}

/// Las anotaciones de la primera página que llevan nombre, con si conservan su apariencia.
fn named(path: &Path) -> Vec<(String, bool)> {
    let doc = Document::load(path).unwrap();
    let page = doc.get_pages()[&1];
    let mut found: Vec<(String, bool)> = doc
        .get_page_annotations(page)
        .unwrap()
        .into_iter()
        .filter_map(|a| {
            let name = a.get(b"T").ok()?.as_str().ok()?;
            Some((String::from_utf8_lossy(name).into_owned(), a.has(b"AP")))
        })
        .collect();
    found.sort();
    found
}

fn plain(dir: &Path, spec: &Spec<'_>) -> PathBuf {
    write(&dir.join("a.pdf"), spec)
}

fn assert_notices(outcome: &JobOutcome, words: &[&str]) {
    assert_eq!(outcome.notices.len(), words.len(), "{:?}", outcome.notices);
    for word in words {
        assert!(
            outcome.notices.iter().any(|n| n.contains(word)),
            "falta «{word}» en {:?}",
            outcome.notices
        );
    }
}

fn with_field(value: &str) -> Spec<'_> {
    Spec {
        field: Some(Field {
            value,
            need_appearances: true,
            drawn: None,
        }),
        ..spec(1)
    }
}

const KEPT: [&str; 6] = [
    "FileAttachment",
    "Screen",
    "RichMedia",
    "3D",
    "Sound",
    "Movie",
];

#[test]
fn attachments_and_media_stay_as_annotations() {
    let q = qpdf_or_skip!();
    // Con y sin campos (con ellos el documento pasa por PDFium) y con y sin cifrado.
    for form in [false, true] {
        for locked in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let base = if form { with_field("dato") } else { spec(1) };
            let mut input = plain(tmp.path(), &base);
            amend(&input, |doc, page| {
                let appearance = black(doc);
                let data = doc.add_object(Stream::new(
                    dictionary! { "Type" => "EmbeddedFile" },
                    b"contenido-adjunto".to_vec(),
                ));
                let file = doc.add_object(dictionary! {
                    "Type" => "Filespec", "F" => Object::string_literal("nota.txt"),
                    "EF" => dictionary! { "F" => data },
                });
                for (column, subtype) in (0..).zip(KEPT) {
                    let mut annotation = boxed(subtype, subtype, column, appearance);
                    if subtype == "FileAttachment" {
                        annotation.set("FS", file);
                    }
                    add_annotation(doc, page, annotation);
                }
            });
            let password = locked.then(|| {
                input = encrypt(&q, &input, "c.pdf", "usuario", "dueno", &["--print=none"]);
                "usuario"
            });

            let outcome = exec(&q, &DocOp::Flatten, &input, password).unwrap();

            let out = output(&outcome);
            assert_notices(&outcome, &[]);
            let unlocked = password.map(|p| exec(&q, &DocOp::Unlock, out, Some(p)).unwrap());
            let readable = unlocked.as_ref().map_or(out, |o| output(o));
            let mut expected: Vec<(String, bool)> =
                KEPT.iter().map(|&k| (k.to_owned(), true)).collect();
            expected.sort();
            assert_eq!(named(readable), expected, "form={form} locked={locked}");
            let doc = Document::load(readable).unwrap();
            let attached = doc.objects.values().any(|o| {
                o.as_stream().is_ok_and(|s| {
                    s.decompressed_content()
                        .unwrap_or_else(|_| s.content.clone())
                        == b"contenido-adjunto"
                })
            });
            assert!(attached, "se perdió el archivo adjunto");
        }
    }
}

/// Sin una apariencia que pintar, qpdf la tiraría.
#[test]
fn annotation_without_a_selected_appearance_stays() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = plain(tmp.path(), &spec(1));
    amend(&input, |doc, page| {
        let appearance = black(doc);
        let mut annotation = boxed("Stamp", "estados", 0, appearance);
        annotation.set(
            "AP",
            dictionary! { "N" => dictionary! { "Uno" => appearance } },
        );
        add_annotation(doc, page, annotation);
    });

    let outcome = exec(&q, &DocOp::Flatten, &input, None).unwrap();

    assert_eq!(named(output(&outcome)), [("estados".to_owned(), true)]);
}

#[test]
fn hidden_content_stays_hidden() {
    let q = qpdf_or_skip!();
    for form in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let base = if form { with_field("dato") } else { spec(1) };
        let input = plain(tmp.path(), &base);
        amend(&input, |doc, page| {
            let appearance = black(doc);
            let off = doc.add_object(
                dictionary! { "Type" => "OCG", "Name" => Object::string_literal("off") },
            );
            let on = doc.add_object(
                dictionary! { "Type" => "OCG", "Name" => Object::string_literal("on") },
            );
            let both = doc.add_object(dictionary! {
                "Type" => "OCMD", "P" => "AllOn", "OCGs" => vec![on.into(), off.into()],
            });
            catalog(doc).set(
                "OCProperties",
                dictionary! {
                    "OCGs" => vec![off.into(), on.into()],
                    "D" => dictionary! { "OFF" => vec![off.into()] },
                },
            );
            add_annotation(doc, page, boxed("Stamp", "a-visible", 0, appearance));
            let mut no_view = boxed("Stamp", "b-noview", 1, appearance);
            no_view.set("F", 32);
            add_annotation(doc, page, no_view);
            let mut hidden = boxed("Stamp", "c-hidden", 2, appearance);
            hidden.set("F", 2);
            add_annotation(doc, page, hidden);
            for (column, name, layer) in [
                (3, "d-capa-off", off),
                (4, "e-capa-on", on),
                (5, "f-ocmd", both),
            ] {
                let mut annotation = boxed("Stamp", name, column, appearance);
                annotation.set("OC", layer);
                add_annotation(doc, page, annotation);
            }
        });

        let outcome = exec(&q, &DocOp::Flatten, &input, None).unwrap();

        let out = output(&outcome);
        assert_notices(&outcome, &["oculto"]);
        // PDFium no mira el `/OC` de una anotación: lo que importa es qué pasó a ser página.
        let content = without_annotations(out);
        let seen: Vec<bool> = (0..6).map(|c| painted(&content, None, c)).collect();
        assert_eq!(
            seen,
            [true, false, false, false, true, false],
            "form={form}"
        );
        // Lo oculto sigue ahí, como anotación y con su apariencia; lo visible es ya página.
        let left: Vec<(String, bool)> = ["b-noview", "c-hidden", "d-capa-off", "f-ocmd"]
            .map(|n| (n.to_owned(), true))
            .into();
        assert_eq!(named(out), left, "form={form}");
    }
}

#[test]
fn comments_with_text_are_announced() {
    let q = qpdf_or_skip!();
    for (contents, words) in [(Some("revisar"), &["comentarios"][..]), (None, &[][..])] {
        let tmp = tempfile::tempdir().unwrap();
        let input = plain(tmp.path(), &spec(1));
        amend(&input, |doc, page| {
            let appearance = black(doc);
            let mut note = boxed("Square", "nota", 0, appearance);
            if let Some(contents) = contents {
                note.set("Contents", Object::string_literal(contents));
            }
            add_annotation(doc, page, note);
        });

        let outcome = exec(&q, &DocOp::Flatten, &input, None).unwrap();

        assert_notices(&outcome, words);
        assert!(painted(output(&outcome), None, 0));
    }
}

/// Un formulario solo XFA (`/NeedsRendering`): lo que lleva no está en las páginas.
#[test]
fn dynamic_xfa_is_refused() {
    let q = qpdf_or_skip!();
    for (fields, needs_rendering) in [(false, true), (false, false), (true, true)] {
        let tmp = tempfile::tempdir().unwrap();
        let base = if fields { with_field("dato") } else { spec(1) };
        let input = plain(tmp.path(), &base);
        amend(&input, |doc, _| add_xfa(doc, needs_rendering));

        let error = exec(&q, &DocOp::Flatten, &input, None).unwrap_err();

        assert_eq!(error.code, ErrorCode::Unsupported);
        assert!(error.user_detail);
        assert!(error.detail.unwrap().contains("XFA"));
    }
}

#[test]
fn hybrid_xfa_is_announced() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = plain(tmp.path(), &with_field("Begoña"));
    amend(&input, |doc, _| add_xfa(doc, false));

    let outcome = exec(&q, &DocOp::Flatten, &input, None).unwrap();

    assert_notices(&outcome, &["XFA"]);
    assert!(read(output(&outcome), None).text[0].contains("Begoña"));
}

fn add_xfa(doc: &mut Document, needs_rendering: bool) {
    let xdp = doc.add_object(Stream::new(
        Dictionary::new(),
        b"<xdp:xdp xmlns:xdp='http://ns.adobe.com/xdp/'><datos>secreto</datos></xdp:xdp>".to_vec(),
    ));
    let root = catalog(doc);
    if needs_rendering {
        root.set("NeedsRendering", true);
    }
    let form = root.get(b"AcroForm").and_then(Object::as_reference).ok();
    match form {
        Some(id) => doc.get_dictionary_mut(id).unwrap().set("XFA", xdp),
        None => catalog(doc).set(
            "AcroForm",
            dictionary! { "Fields" => Vec::<Object>::new(), "XFA" => xdp },
        ),
    }
}

/// `/AP` puede ser una referencia a un diccionario, no el diccionario.
#[test]
fn indirect_appearance_dictionaries_are_followed() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = plain(
        tmp.path(),
        &Spec {
            field: Some(Field {
                value: "dato",
                need_appearances: false,
                drawn: Some("DIBUJADO"),
            }),
            ..spec(1)
        },
    );
    amend(&input, |doc, page| {
        let widget = doc.get_page_annotations(page).unwrap()[0]
            .get(b"AP")
            .unwrap()
            .as_dict()
            .unwrap()
            .clone();
        let indirect = doc.add_object(widget);
        let first = doc
            .get_dictionary(page)
            .unwrap()
            .get(b"Annots")
            .unwrap()
            .as_array()
            .unwrap()[0]
            .as_reference()
            .unwrap();
        doc.get_dictionary_mut(first).unwrap().set("AP", indirect);
        // Y una anotación corriente igual, con los estados también aparte.
        let appearance = black(doc);
        let states = doc.add_object(dictionary! { "Uno" => appearance });
        let normal = doc.add_object(dictionary! { "N" => states });
        let mut stamp = boxed("Stamp", "sello", 0, appearance);
        stamp.set("AP", normal);
        stamp.set("AS", "Uno");
        add_annotation(doc, page, stamp);
    });

    let outcome = exec(&q, &DocOp::Flatten, &input, None).unwrap();

    let out = output(&outcome);
    assert!(read(out, None).text[0].contains("DIBUJADO"));
    assert!(painted(out, None, 0));
    assert_eq!(read(out, None).annotations, 0);
}

#[test]
fn very_wide_and_very_tall_pages_with_a_form() {
    let q = qpdf_or_skip!();
    for (width, height) in [(14400, 99), (99, 14400)] {
        let tmp = tempfile::tempdir().unwrap();
        let input = plain(tmp.path(), &with_field("dato"));
        amend(&input, |doc, page| {
            let size = vec![0.into(), 0.into(), width.into(), height.into()];
            doc.get_dictionary_mut(page).unwrap().set("MediaBox", size);
            // El campo, dentro de la página.
            let annotations = doc.get_dictionary(page).unwrap().get(b"Annots").unwrap();
            let widget = annotations.as_array().unwrap()[0].as_reference().unwrap();
            let rect = vec![2.into(), 20.into(), 90.into(), 50.into()];
            doc.get_dictionary_mut(widget).unwrap().set("Rect", rect);
        });

        let outcome = exec(&q, &DocOp::Flatten, &input, None).unwrap();

        let seen = read(output(&outcome), None);
        assert!(seen.text[0].contains("dato"), "{width}×{height}: {seen:?}");
    }
}

/// Cambia `from` por `to` (igual de largo) para escribir números que qpdf no sabe poner en JSON.
fn patch(path: &Path, from: &str, to: &str) {
    assert_eq!(from.len(), to.len());
    let mut bytes = fs::read(path).unwrap();
    let at = bytes
        .windows(from.len())
        .position(|w| w == from.as_bytes())
        .unwrap();
    bytes[at..at + to.len()].copy_from_slice(to.as_bytes());
    fs::write(path, bytes).unwrap();
}

#[test]
fn an_unreadable_report_does_not_silence_the_signature() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = plain(
        tmp.path(),
        &Spec {
            signed: true,
            ..spec(1)
        },
    );
    // Un campo cuyo valor sale en el informe como `+.5`, que no es JSON.
    amend(&input, |doc, page| {
        add_annotation(
            doc,
            page,
            dictionary! {
                "FT" => "Tx", "T" => Object::string_literal("raro"), "V" => Object::Real(0.5),
                "Type" => "Annot", "Subtype" => "Widget", "P" => page,
                "Rect" => vec![0.into(), 0.into(), 0.into(), 0.into()],
            },
        );
        let annotations = doc.get_dictionary(page).unwrap().get(b"Annots").unwrap();
        let field = annotations
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .as_reference()
            .unwrap();
        let form = catalog(doc)
            .get(b"AcroForm")
            .unwrap()
            .as_reference()
            .unwrap();
        doc.get_dictionary_mut(form)
            .unwrap()
            .get_mut(b"Fields")
            .unwrap()
            .as_array_mut()
            .unwrap()
            .push(field.into());
    });
    patch(&input, "/V 0.5", "/V +.5");

    for op in [
        DocOp::Flatten,
        DocOp::Protect {
            new_password: "x".to_owned(),
        },
    ] {
        let outcome = exec(&q, &op, &input, None).unwrap();

        assert!(
            outcome.notices.iter().any(|n| n.contains("firma")),
            "{op:?}: {:?}",
            outcome.notices
        );
        fs::remove_file(output(&outcome)).unwrap();
    }
}

#[test]
fn an_unreadable_structure_does_not_lose_the_attachment() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = plain(tmp.path(), &spec(1));
    amend(&input, |doc, page| {
        let appearance = black(doc);
        let mut annotation = boxed("FileAttachment", "adjunto", 0, appearance);
        annotation.set("CA", Object::Real(0.5));
        add_annotation(doc, page, annotation);
    });
    patch(&input, "/CA 0.5", "/CA +.5");

    let outcome = exec(&q, &DocOp::Flatten, &input, None).unwrap();

    assert_eq!(named(output(&outcome)), [("adjunto".to_owned(), true)]);
}

/// Lo que no puede quedar en ningún objeto de una copia con los comentarios aplanados.
const PRIVATE: [&str; 2] = ["SECRETO", "AutorPrivado"];

/// Todos los objetos del PDF tal como los cuenta `qpdf --json`.
fn every_object(qpdf: &Qpdf, path: &Path, password: Option<&str>) -> String {
    let mut args: Vec<String> = password
        .map(|p| format!("--password={p}"))
        .into_iter()
        .collect();
    args.extend(["--json=2", "--json-key=qpdf"].map(str::to_owned));
    args.push(path.to_str().unwrap().to_owned());
    qpdf.run(&args, &ctx()).unwrap().stdout
}

/// Una anotación con el texto y el autor que no pueden sobrevivir.
fn authored(subtype: &str, column: i64) -> Dictionary {
    let left = 20 + 30 * column;
    dictionary! {
        "Type" => "Annot", "Subtype" => subtype,
        "Rect" => vec![left.into(), 200.into(), (left + 20).into(), 220.into()],
        "Contents" => Object::string_literal("SECRETO-COMENTARIO"),
        "RC" => Object::string_literal("<body><p>SECRETO-RICO</p></body>"),
        "T" => Object::string_literal("AutorPrivado"),
        "Subj" => Object::string_literal("SECRETO-ASUNTO"),
    }
}

/// Un comentario como los de Acrobat: marcado con nota emergente y respuestas; y otro escrito
/// directamente en `/Annots`, con el texto en un objeto aparte.
fn add_comments(doc: &mut Document, page: ObjectId) {
    let appearance = black(doc);
    let (note, popup, reply) = (
        doc.new_object_id(),
        doc.new_object_id(),
        doc.new_object_id(),
    );

    let mut square = authored("Square", 0);
    square.set("AP", dictionary! { "N" => appearance });
    square.set("Popup", popup);
    doc.objects.insert(note, square.into());
    let mut bubble = authored("Popup", 1);
    bubble.set("Parent", note);
    doc.objects.insert(popup, bubble.into());
    // Una respuesta sin apariencia, la respuesta a la respuesta y un estado de revisión oculto.
    let mut answer = authored("Text", 0);
    answer.set("IRT", note);
    doc.objects.insert(reply, answer.into());
    let mut again = authored("Text", 0);
    again.set("IRT", reply);
    let again = doc.add_object(again);
    let mut state = authored("Text", 0);
    state.set("IRT", note);
    state.set("F", 30);
    let state = doc.add_object(state);

    // La nota de este no apunta de vuelta: solo se llega a ella por `/Popup`.
    let loose = doc.add_object(authored("Popup", 3));
    let text = doc.add_object(Object::string_literal("SECRETO-INDIRECTO"));
    let mut inline = authored("Square", 2);
    inline.set("Contents", text);
    inline.set("AP", dictionary! { "N" => appearance });
    inline.set("Popup", loose);

    let dict = doc.get_dictionary_mut(page).unwrap();
    if !dict.has(b"Annots") {
        dict.set("Annots", Vec::<Object>::new());
    }
    let annotations = dict.get_mut(b"Annots").unwrap().as_array_mut().unwrap();
    for id in [note, popup, reply, again, state, loose] {
        annotations.push(id.into());
    }
    annotations.push(inline.into());
}

#[test]
fn flattened_comments_leave_no_text_or_author() {
    let q = qpdf_or_skip!();
    // Con campos el documento pasa antes por PDFium.
    for form in [false, true] {
        for locked in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let base = if form { with_field("dato") } else { spec(1) };
            let mut input = plain(tmp.path(), &base);
            amend(&input, add_comments);
            let password = locked.then(|| {
                input = encrypt(&q, &input, "c.pdf", "usuario", "dueno", &["--print=none"]);
                "usuario"
            });
            let before = every_object(&q, &input, password);
            assert!(PRIVATE.iter().all(|p| before.contains(p)));

            let outcome = exec(&q, &DocOp::Flatten, &input, password).unwrap();

            let out = output(&outcome);
            let objects = every_object(&q, out, password);
            let left: Vec<&str> = objects
                .lines()
                .filter(|line| PRIVATE.iter().any(|p| line.contains(p)))
                .collect();
            assert!(left.is_empty(), "form={form} locked={locked}: {left:#?}");
            assert_notices(&outcome, &["comentarios"]);
            // Se ve como antes, iconos de las respuestas incluidos.
            let seen = |path: &Path| {
                let doc = pdfium().open(path, password).unwrap();
                let image = doc.render_page(0, 300).unwrap();
                [0, 2].map(|column| image.get_pixel(30 + 30 * column, 90).0)
            };
            assert_eq!(seen(out), seen(&input), "form={form} locked={locked}");
            assert!(painted(out, password, 2));
        }
    }
}

/// Sin apariencia no hay qué fundir: se queda como estaba y se dice.
#[test]
fn comments_left_as_annotations_are_announced() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = plain(tmp.path(), &spec(1));
    amend(&input, |doc, page| {
        add_annotation(doc, page, authored("Highlight", 0));
    });

    let outcome = exec(&q, &DocOp::Flatten, &input, None).unwrap();

    assert_notices(&outcome, &["siguen como anotaciones"]);
    assert!(every_object(&q, output(&outcome), None).contains("SECRETO-COMENTARIO"));
}
