//! Anotar. Lo nuevo se mide con PDFium (se ve donde se puso) y se relee con lopdf (sigue siendo
//! una anotación); lo quitado no puede quedar en ningún objeto de la copia.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::path::{Path, PathBuf};

use common::{ctx, encrypt, exec, exec_with, name, output, pdfium, spec, try_read, write};
use image::RgbaImage;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use sp_core::{CancelToken, ErrorCode, JobCtx};
use sp_docops::{
    Annotation, AnnotationRef, Box2, DocOp, Existing, Mark, Rgb, list_annotations, page_text_lines,
    page_views,
};

const SCALE: f32 = 3.0;
const RED: Rgb = Rgb(220, 20, 20);
const YELLOW: Rgb = Rgb(255, 212, 0);

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn area(x: f32, y: f32, w: f32, h: f32) -> Box2 {
    Box2 { x, y, w, h }
}

fn rect_object(r: [i64; 4]) -> Object {
    Object::Array(r.iter().map(|&n| n.into()).collect())
}

/// Una página en blanco con giro y `CropBox` como se pidan.
fn blank(dir: &Path, crop: Option<[i64; 4]>, rotate: i64) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let mut page = dictionary! {
        "Type" => "Page", "Parent" => tree,
        "MediaBox" => rect_object([0, 0, 400, 500]), "Rotate" => rotate,
    };
    if let Some(crop) = crop {
        page.set("CropBox", rect_object(crop));
    }
    let page = d.add_object(page);
    d.objects.insert(
        tree,
        dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] }.into(),
    );
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    d.trailer.set("Root", catalog);
    let path = dir.join("doc.pdf");
    d.save(&path).unwrap();
    path
}

fn add(marks: Vec<(u32, Mark)>) -> DocOp {
    DocOp::Annotate {
        add: marks
            .into_iter()
            .map(|(page, mark)| Annotation { page, mark })
            .collect(),
        remove: Vec::new(),
    }
}

fn remove(refs: Vec<AnnotationRef>) -> DocOp {
    DocOp::Annotate {
        add: Vec::new(),
        remove: refs,
    }
}

fn shot(path: &Path) -> RgbaImage {
    let doc = pdfium().open(path, None).unwrap();
    let (width, _) = doc.page_size_pt(0);
    doc.render_page(0, (width * SCALE).round() as u32).unwrap()
}

/// El recuadro, en unidades del visor, de lo que no es blanco.
fn painted(image: &RgbaImage) -> Option<[f32; 4]> {
    let mut found: Option<[u32; 4]> = None;
    for (x, y, p) in image.enumerate_pixels() {
        if p.0[0] < 235 || p.0[1] < 235 || p.0[2] < 235 {
            let b = found.get_or_insert([x, y, x + 1, y + 1]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
        }
    }
    found.map(|b| b.map(|v| v as f32 / SCALE))
}

fn close(found: [f32; 4], wanted: Box2, slack: f32, what: &str) {
    let wanted = [wanted.x, wanted.y, wanted.x + wanted.w, wanted.y + wanted.h];
    for (f, w) in found.iter().zip(wanted) {
        assert!((f - w).abs() <= slack, "{what}: {found:?} != {wanted:?}");
    }
}

/// Las anotaciones de la primera página.
fn annotations(path: &Path) -> Vec<Dictionary> {
    let d = Document::load(path).unwrap();
    let page = *d.get_pages().get(&1).unwrap();
    let page = d.get_dictionary(page).unwrap();
    let Ok(list) = page.get(b"Annots") else {
        return Vec::new();
    };
    let (_, list) = d.dereference(list).unwrap();
    list.as_array()
        .unwrap()
        .iter()
        .map(|a| d.dereference(a).unwrap().1.as_dict().unwrap().clone())
        .collect()
}

fn subtype(a: &Dictionary) -> String {
    String::from_utf8_lossy(a.get(b"Subtype").unwrap().as_name().unwrap()).into_owned()
}

/// Cada clase: (nombre del PDF, marca, lo que tiene que quedar pintado, holgura).
fn cases() -> Vec<(&'static str, Mark, Box2, f32)> {
    let zone = area(40.0, 60.0, 120.0, 20.0);
    vec![
        (
            "Highlight",
            Mark::Highlight {
                rects: vec![zone],
                color: YELLOW,
            },
            zone,
            1.5,
        ),
        (
            "Underline",
            Mark::Underline {
                rects: vec![zone],
                color: RED,
            },
            area(40.0, 78.0, 120.0, 2.0),
            1.5,
        ),
        (
            "StrikeOut",
            Mark::Strikeout {
                rects: vec![zone],
                color: RED,
            },
            area(40.0, 69.0, 120.0, 2.0),
            1.5,
        ),
        (
            // Una línea ondulada al pie de la zona.
            "Squiggly",
            Mark::Squiggly {
                rects: vec![zone],
                color: RED,
            },
            area(40.0, 77.2, 120.0, 3.2),
            1.5,
        ),
        (
            // Tapa la zona entera.
            "Redact",
            Mark::Redact { rects: vec![zone] },
            zone,
            1.5,
        ),
        (
            "Square",
            Mark::Square {
                at: area(50.0, 100.0, 80.0, 40.0),
                color: RED,
                width: 4.0,
            },
            area(48.0, 98.0, 84.0, 44.0),
            1.5,
        ),
        (
            "Circle",
            Mark::Circle {
                at: area(50.0, 100.0, 80.0, 40.0),
                color: RED,
                width: 4.0,
            },
            area(48.0, 98.0, 84.0, 44.0),
            1.5,
        ),
        (
            "Line",
            Mark::Line {
                from: [30.0, 200.0],
                to: [130.0, 260.0],
                color: RED,
                width: 4.0,
            },
            area(28.0, 198.0, 104.0, 64.0),
            2.0,
        ),
        (
            "Line",
            Mark::Arrow {
                from: [30.0, 200.0],
                to: [130.0, 200.0],
                color: RED,
                width: 4.0,
            },
            area(28.0, 192.0, 102.0, 16.0),
            2.0,
        ),
        (
            "Ink",
            Mark::Ink {
                points: vec![[60.0, 150.0], [90.0, 190.0], [140.0, 160.0]],
                color: RED,
                width: 4.0,
            },
            area(58.0, 148.0, 84.0, 44.0),
            2.0,
        ),
        (
            "Text",
            Mark::Note {
                at: [70.0, 90.0],
                text: "una nota".to_owned(),
                color: YELLOW,
            },
            area(70.0, 90.0, 20.0, 20.0),
            2.0,
        ),
    ]
}

#[test]
fn each_mark_shows_where_placed_and_stays_an_annotation() {
    let q = qpdf_or_skip!();
    for rotate in [0, 90, 180, 270] {
        for crop in [None, Some([30, 40, 370, 460])] {
            for (kind, mark, wanted, slack) in cases() {
                let what = format!("{kind} giro {rotate} crop {crop:?}");
                let tmp = dir();
                let input = blank(tmp.path(), crop, rotate);
                let outcome = exec(&q, &add(vec![(1, mark)]), &input, None).unwrap();
                let out = output(&outcome);
                assert_eq!(name(out), "doc-anotado.pdf");

                let found = painted(&shot(out)).unwrap_or_else(|| panic!("{what}: no se ve"));
                close(found, wanted, slack, &what);

                let list = annotations(out);
                assert_eq!(list.len(), 1, "{what}");
                let a = &list[0];
                assert_eq!(subtype(a), kind, "{what}");
                // Imprimible; las notas, además, sin girar ni ampliar.
                let flags = a.get(b"F").unwrap().as_i64().unwrap();
                assert_eq!(flags, if kind == "Text" { 28 } else { 4 }, "{what}");
                assert!(a.get(b"AP").is_ok(), "{what}: sin apariencia");
                assert!(a.get(b"NM").is_ok(), "{what}: sin /NM");
                assert!(a.get(b"T").is_err(), "{what}: con autor");
                let listed = list_annotations(&q, out, None, &ctx()).unwrap();
                assert_eq!(listed.len(), 1, "{what}");
                // Lo que dice la lista está donde se ve.
                let at = listed[0].at;
                assert!(
                    at.x <= found[0] + 1.0
                        && at.y <= found[1] + 1.0
                        && at.x + at.w >= found[2] - 1.0
                        && at.y + at.h >= found[3] - 1.0,
                    "{what}: {at:?} no contiene {found:?}"
                );
            }
        }
    }
}

#[test]
fn a_redaction_mark_says_it_removes_nothing_yet_and_can_be_listed_and_removed() {
    let q = qpdf_or_skip!();
    let tmp = dir();
    let input = blank(tmp.path(), None, 0);
    let zone = area(40.0, 60.0, 120.0, 20.0);
    let marked = exec(
        &q,
        &add(vec![(1, Mark::Redact { rects: vec![zone] })]),
        &input,
        None,
    )
    .unwrap();
    assert!(
        marked
            .notices
            .iter()
            .any(|n| n.contains("todavía no eliminan nada")),
        "{:?}",
        marked.notices
    );
    let out = output(&marked);
    let a = &annotations(out)[0];
    // Con qué se rellenará y un trozo por recuadro.
    assert_eq!(a.get(b"IC").unwrap().as_array().unwrap().len(), 3);
    assert_eq!(a.get(b"QuadPoints").unwrap().as_array().unwrap().len(), 8);
    let list = listed(&q, out);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].kind, "redact");
    // Se puede quitar como cualquier otra: el documento vuelve a no tener anotaciones.
    let op = DocOp::Annotate {
        add: vec![],
        remove: vec![list[0].id.clone()],
    };
    let cleared = exec(&q, &op, out, None).unwrap();
    assert!(annotations(output(&cleared)).is_empty());
    // Otra marca cualquiera no lleva el aviso.
    let other = exec(&q, &add(vec![(1, cases()[0].1.clone())]), &input, None).unwrap();
    assert!(!other.notices.iter().any(|n| n.contains("redacción")));
}

#[test]
fn several_marks_at_once_get_distinct_names() {
    let q = qpdf_or_skip!();
    let tmp = dir();
    let input = blank(tmp.path(), None, 0);
    let marks = cases().into_iter().map(|c| (1, c.1)).collect::<Vec<_>>();
    let count = marks.len();
    let outcome = exec(&q, &add(marks), &input, None).unwrap();

    let list = annotations(output(&outcome));
    assert_eq!(list.len(), count);
    let mut names: Vec<Vec<u8>> = list
        .iter()
        .map(|a| a.get(b"NM").unwrap().as_str().unwrap().to_vec())
        .collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count);
    // Sin la fecha: ni en nanosegundos, ni en milisegundos, ni en segundos, en ninguna mitad.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let day = 86_400_u128;
    let near = |v: u128| {
        [
            (now.as_nanos(), day * 1_000_000_000),
            (now.as_millis(), day * 1000),
            (u128::from(now.as_secs()), day),
        ]
        .iter()
        .any(|&(t, slack)| v + slack >= t && v <= t + slack)
    };
    for name in &names {
        let name = String::from_utf8(name.clone()).unwrap();
        let hex = name.strip_prefix("seraphin-").expect(&name);
        assert_eq!(hex.len(), 32, "{name}");
        let whole = u128::from_str_radix(hex, 16).unwrap();
        let parts = [whole, whole >> 64, whole & u128::from(u64::MAX)];
        assert!(!parts.iter().any(|&p| near(p)), "{name} lleva la fecha");
    }
    // Otra vez, otros nombres: no salen del documento ni del momento.
    let again = exec(&q, &add(vec![(1, cases()[0].1.clone())]), &input, None).unwrap();
    let other = annotations(output(&again))[0]
        .get(b"NM")
        .unwrap()
        .as_str()
        .unwrap()
        .to_vec();
    assert!(!names.contains(&other));
    // El texto de la nota va en la anotación, no se dibuja en la página.
    let note = list.iter().find(|a| subtype(a) == "Text").unwrap();
    assert!(note.get(b"Contents").is_ok());
}

// --- Quitar ------------------------------------------------------------------------------------

/// Una cadena que no puede quedar tras quitar el comentario que la lleva.
const GONE: [&str; 9] = [
    "SECRETO-TEXTO",
    "SECRETO-AUTOR",
    "SECRETO-RICO",
    "SECRETO-POPUP",
    "SECRETO-ESTADO",
    "SECRETO-ALT",
    "SECRETO-APARIENCIA",
    "SECRETO-DIRECTO",
    "SECRETO-INDIRECTO",
];

fn text_object(text: &str) -> Object {
    Object::string_literal(text)
}

/// Comentarios con nota emergente, respuesta visible, marca de estado oculta y estructura de
/// accesibilidad, junto a un enlace, un campo y otros comentarios. El orden en `/Annots` es:
/// 0 resaltado (a quitar), 1 su nota emergente, 2 respuesta, 3 estado, 4 enlace, 5 campo,
/// 6 comentario que se queda, 7 nota directa en la lista.
fn commented(dir: &Path) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let page = d.new_object_id();
    let ids: Vec<ObjectId> = (0..7).map(|_| d.new_object_id()).collect();
    let [mark, popup, reply, state, link, widget, kept] = ids[..] else {
        unreachable!()
    };
    let rect = |y: i64| rect_object([20, y, 120, y + 20]);
    let appearance = d.add_object(Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => rect_object([20, 400, 120, 420]) },
        b"1 0.8 0 rg 20 400 100 20 re f % SECRETO-APARIENCIA".to_vec(),
    ));
    let rich = d.add_object(Stream::new(
        Dictionary::new(),
        b"<body>SECRETO-RICO</body>".to_vec(),
    ));
    let indirect = d.add_object(text_object("SECRETO-INDIRECTO"));
    let elem = d.new_object_id();
    d.objects.insert(
        mark,
        dictionary! {
            "Type" => "Annot", "Subtype" => "Highlight", "Rect" => rect(400),
            "QuadPoints" => vec![20.into(), 420.into(), 120.into(), 420.into(), 20.into(), 400.into(), 120.into(), 400.into()],
            "Contents" => text_object("SECRETO-TEXTO"), "T" => text_object("SECRETO-AUTOR"),
            "Subj" => indirect, "RC" => rich, "Popup" => popup, "F" => 4,
            "StructParent" => 0, "AP" => dictionary! { "N" => appearance },
        }
        .into(),
    );
    d.objects.insert(
        popup,
        dictionary! {
            "Type" => "Annot", "Subtype" => "Popup", "Rect" => rect(400), "Parent" => mark,
            "Contents" => text_object("SECRETO-POPUP"),
        }
        .into(),
    );
    d.objects.insert(
        reply,
        dictionary! {
            "Type" => "Annot", "Subtype" => "Text", "Rect" => rect(300), "IRT" => mark,
            "RT" => "R", "Contents" => text_object("respuesta-que-se-queda"),
        }
        .into(),
    );
    d.objects.insert(
        state,
        dictionary! {
            "Type" => "Annot", "Subtype" => "Text", "Rect" => rect(400), "IRT" => mark,
            "F" => 30, "State" => text_object("Accepted"), "T" => text_object("SECRETO-ESTADO"),
        }
        .into(),
    );
    d.objects.insert(
        link,
        dictionary! {
            "Type" => "Annot", "Subtype" => "Link", "Rect" => rect(200),
            "A" => dictionary! { "S" => "URI", "URI" => text_object("https://example.invalid/x") },
        }
        .into(),
    );
    d.objects.insert(
        widget,
        dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "T" => text_object("campo"),
            "V" => text_object("valor-del-campo"), "Rect" => rect(100), "P" => page,
        }
        .into(),
    );
    d.objects.insert(
        kept,
        dictionary! {
            "Type" => "Annot", "Subtype" => "Square", "Rect" => rect(50),
            "Contents" => text_object("comentario-que-se-queda"), "T" => text_object("otra-persona"),
        }
        .into(),
    );
    let direct = dictionary! {
        "Type" => "Annot", "Subtype" => "Text", "Rect" => rect(10),
        "Contents" => text_object("SECRETO-DIRECTO"),
    };
    let mut annots: Vec<Object> = ids.iter().map(|&id| id.into()).collect();
    annots.push(direct.into());
    d.objects.insert(
        page,
        dictionary! {
            "Type" => "Page", "Parent" => tree, "MediaBox" => rect_object([0, 0, 400, 500]),
            "Annots" => annots, "StructParents" => 1,
        }
        .into(),
    );
    d.objects.insert(
        tree,
        dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] }.into(),
    );
    let root = d.new_object_id();
    d.objects.insert(
        elem,
        dictionary! {
            "Type" => "StructElem", "S" => "Annot", "P" => root, "Pg" => page,
            "Alt" => text_object("SECRETO-ALT"),
            "K" => vec![dictionary! { "Type" => "OBJR", "Obj" => mark, "Pg" => page }.into()],
        }
        .into(),
    );
    d.objects.insert(
        root,
        dictionary! {
            "Type" => "StructTreeRoot", "K" => elem,
            "ParentTree" => dictionary! { "Nums" => vec![0.into(), elem.into()] },
        }
        .into(),
    );
    let catalog = d.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => tree, "StructTreeRoot" => root,
        "AcroForm" => dictionary! { "Fields" => vec![widget.into()] },
    });
    d.trailer.set("Root", catalog);
    let path = dir.join("doc.pdf");
    d.save(&path).unwrap();
    path
}

/// Todo lo que hay en el archivo: el diccionario de cada objeto y los flujos descomprimidos.
fn everything(path: &Path) -> Vec<u8> {
    let d = Document::load(path).unwrap();
    let mut all = Vec::new();
    for object in d.objects.values() {
        all.extend(format!("{object:?}").into_bytes());
        if let Ok(stream) = object.as_stream() {
            all.extend(
                stream
                    .decompressed_content()
                    .unwrap_or_else(|_| stream.content.clone()),
            );
        }
    }
    all
}

fn holds(path: &Path, text: &str) -> bool {
    // `Debug` de lopdf escribe las cadenas como texto.
    everything(path)
        .windows(text.len())
        .any(|w| w == text.as_bytes())
}

fn listed(q: &sp_organize::Qpdf, path: &Path) -> Vec<Existing> {
    list_annotations(q, path, None, &ctx()).unwrap()
}

fn pick(all: &[Existing], index: u32) -> AnnotationRef {
    all.iter()
        .find(|a| a.id.index == index)
        .unwrap_or_else(|| panic!("no está la {index}"))
        .id
        .clone()
}

#[test]
fn lists_only_what_can_be_removed_and_never_the_author() {
    let q = qpdf_or_skip!();
    let tmp = dir();
    let input = commented(tmp.path());
    let all = listed(&q, &input);

    // Ni la nota emergente, ni la marca de estado oculta, ni el enlace, ni el campo.
    let found: Vec<(u32, &str, bool)> = all.iter().map(|a| (a.id.index, a.kind, a.reply)).collect();
    assert_eq!(
        found,
        [
            (0, "highlight", false),
            (2, "note", true),
            (6, "square", false),
            (7, "note", false),
        ]
    );
    assert_eq!(all[0].text, "SECRETO-TEXTO");
    close(
        [
            all[0].at.x,
            all[0].at.y,
            all[0].at.x + all[0].at.w,
            all[0].at.y + all[0].at.h,
        ],
        area(20.0, 80.0, 100.0, 20.0),
        0.1,
        "recuadro",
    );
    let json = serde_json::to_string(&all).unwrap();
    assert!(!json.contains("SECRETO-AUTOR") && !json.contains("otra-persona"));
}

#[test]
fn removes_only_the_chosen_ones_and_leaves_no_trace() {
    let q = qpdf_or_skip!();
    let tmp = dir();
    let input = commented(tmp.path());
    // La prueba vale: todo está en la entrada.
    for text in GONE {
        assert!(holds(&input, text), "{text} no está en la entrada");
    }
    let all = listed(&q, &input);
    let outcome = exec(
        &q,
        &remove(vec![pick(&all, 0), pick(&all, 7)]),
        &input,
        None,
    )
    .unwrap();
    let out = output(&outcome);

    for text in GONE {
        assert!(!holds(out, text), "{text} sigue en la copia");
    }
    for text in [
        "respuesta-que-se-queda",
        "comentario-que-se-queda",
        "otra-persona",
        "valor-del-campo",
        "example.invalid",
    ] {
        assert!(holds(out, text), "se perdió {text}");
    }
    let left = annotations(out);
    let kinds: Vec<String> = left.iter().map(subtype).collect();
    assert_eq!(kinds, ["Text", "Link", "Widget", "Square"]);
    assert!(left[0].get(b"IRT").is_err() && left[0].get(b"RT").is_err());
    assert!(
        outcome.notices.iter().any(|n| n.contains("respuestas")),
        "{:?}",
        outcome.notices
    );
    let doc = pdfium().open(out, None).unwrap();
    assert_eq!(doc.page_count(), 1);
}

#[test]
fn removes_one_of_ours_and_adds_another_in_the_same_run() {
    let q = qpdf_or_skip!();
    let tmp = dir();
    let input = blank(tmp.path(), None, 90);
    let note = |text: &str, x: f32| Mark::Note {
        at: [x, 50.0],
        text: text.to_owned(),
        color: YELLOW,
    };
    let first = exec(
        &q,
        &add(vec![
            (1, note("primera-nota", 30.0)),
            (1, note("segunda-nota", 200.0)),
        ]),
        &input,
        None,
    )
    .unwrap();
    let first = output(&first).to_path_buf();
    let all = listed(&q, &first);
    assert_eq!(all.len(), 2);
    let doomed = all.iter().find(|a| a.text == "primera-nota").unwrap();

    let op = DocOp::Annotate {
        add: vec![Annotation {
            page: 1,
            mark: note("tercera-nota", 100.0),
        }],
        remove: vec![doomed.id.clone()],
    };
    let second = exec(&q, &op, &first, None).unwrap();
    let mut texts: Vec<String> = listed(&q, output(&second))
        .into_iter()
        .map(|a| a.text)
        .collect();
    texts.sort();
    assert_eq!(texts, ["segunda-nota", "tercera-nota"]);
    assert_eq!(annotations(output(&second)).len(), 2);
}

#[test]
fn tagged_input_says_new_annotations_are_not_tagged() {
    let q = qpdf_or_skip!();
    let tmp = dir();
    let note = Mark::Note {
        at: [10.0, 10.0],
        text: "nota".to_owned(),
        color: YELLOW,
    };
    let tagged = exec(
        &q,
        &add(vec![(1, note.clone())]),
        &commented(tmp.path()),
        None,
    )
    .unwrap();
    assert!(
        tagged.notices.iter().any(|n| n.contains("etiquet")),
        "{:?}",
        tagged.notices
    );
    let other = dir();
    let plain = exec(
        &q,
        &add(vec![(1, note)]),
        &blank(other.path(), None, 0),
        None,
    )
    .unwrap();
    assert!(!plain.notices.iter().any(|n| n.contains("etiquet")));
}

/// Dos páginas cuya lista de anotaciones señala el mismo comentario.
fn shared(dir: &Path) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let comment = d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Square", "Rect" => rect_object([20, 20, 80, 60]),
        "Contents" => text_object("SECRETO-COMPARTIDO"),
    });
    let kids: Vec<Object> = (0..2)
        .map(|_| {
            d.add_object(dictionary! {
                "Type" => "Page", "Parent" => tree, "MediaBox" => rect_object([0, 0, 400, 500]),
                "Annots" => vec![comment.into()],
            })
            .into()
        })
        .collect();
    d.objects.insert(
        tree,
        dictionary! { "Type" => "Pages", "Count" => 2, "Kids" => kids }.into(),
    );
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    d.trailer.set("Root", catalog);
    let path = dir.join("doc.pdf");
    d.save(&path).unwrap();
    path
}

#[test]
fn an_annotation_on_several_pages_is_listed_once_and_removed_everywhere() {
    let q = qpdf_or_skip!();
    let tmp = dir();
    let input = shared(tmp.path());
    let all = listed(&q, &input);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].pages, [1, 2]);
    let outcome = exec(&q, &remove(vec![all[0].id.clone()]), &input, None).unwrap();
    let out = output(&outcome);
    assert!(!holds(out, "SECRETO-COMPARTIDO"));
    assert!(listed(&q, out).is_empty());
}

#[test]
fn removes_from_an_encrypted_pdf_and_keeps_its_protection() {
    let q = qpdf_or_skip!();
    let tmp = dir();
    let plain = commented(tmp.path());
    let locked = encrypt(&q, &plain, "cifrado.pdf", "clave", "duena", &[]);
    let all = list_annotations(&q, &locked, Some("clave"), &ctx()).unwrap();
    let outcome = exec(&q, &remove(vec![pick(&all, 0)]), &locked, Some("clave")).unwrap();
    let out = output(&outcome);
    assert!(try_read(out, None).is_none());
    assert!(try_read(out, Some("clave")).unwrap().encrypted);
    let open = tmp.path().join("abierto.pdf");
    q.run(
        &[
            "--password=clave".to_owned(),
            "--decrypt".to_owned(),
            out.to_str().unwrap().to_owned(),
            open.to_str().unwrap().to_owned(),
        ],
        &ctx(),
    )
    .unwrap();
    for text in GONE.iter().filter(|t| **t != "SECRETO-DIRECTO") {
        assert!(!holds(&open, text), "{text} sigue en la copia");
    }
    assert!(
        holds(&open, "SECRETO-DIRECTO"),
        "se quitó lo que no se pidió"
    );
    assert!(holds(&open, "comentario-que-se-queda"));
}

#[test]
fn refuses_what_it_cannot_do() {
    let q = qpdf_or_skip!();
    let tmp = dir();
    let input = commented(tmp.path());
    let all = listed(&q, &input);
    let square = Mark::Square {
        at: area(10.0, 10.0, 20.0, 20.0),
        color: RED,
        width: 1.0,
    };
    let note = |text: String| Mark::Note {
        at: [1.0, 1.0],
        text,
        color: YELLOW,
    };
    let stale = AnnotationRef {
        key: "0000".to_owned(),
        ..pick(&all, 0)
    };
    // Un enlace o un campo no se pueden quitar ni sabiendo dónde están.
    let link = AnnotationRef {
        index: 4,
        ..pick(&all, 0)
    };
    let bad: Vec<DocOp> = vec![
        add(vec![]),
        add(vec![(0, square.clone())]),
        add(vec![(2, square.clone())]),
        add(vec![(1, note("   ".to_owned()))]),
        add(vec![(1, note("x".repeat(5001)))]),
        add(vec![(1, note("a\u{0}b".to_owned()))]),
        add(vec![(
            1,
            Mark::Highlight {
                rects: vec![],
                color: RED,
            },
        )]),
        add(vec![(
            1,
            Mark::Highlight {
                rects: vec![area(0.0, 0.0, 1.0, 1.0); 2001],
                color: RED,
            },
        )]),
        add(vec![(
            1,
            Mark::Underline {
                rects: vec![area(f32::NAN, 0.0, 1.0, 1.0)],
                color: RED,
            },
        )]),
        add(vec![(
            1,
            Mark::Circle {
                at: area(0.0, 0.0, -1.0, 1.0),
                color: RED,
                width: 1.0,
            },
        )]),
        add(vec![(
            1,
            Mark::Ink {
                points: vec![[0.0, 0.0]; 20_001],
                color: RED,
                width: 1.0,
            },
        )]),
        add(vec![(1, square.clone()); 501]),
        remove(vec![stale]),
        remove(vec![link]),
        remove(vec![AnnotationRef {
            page: 9,
            ..pick(&all, 0)
        }]),
    ];
    for op in bad {
        let error = exec(&q, &op, &input, None).unwrap_err();
        assert_eq!(error.code, ErrorCode::Unsupported, "{op:?}: {error:?}");
        assert!(error.user_detail, "{op:?}");
        assert!(!format!("{error:?}").contains("SECRETO"));
    }
}

#[test]
fn encryption_signature_and_cancel() {
    let q = qpdf_or_skip!();
    let tmp = dir();
    let mut options = spec(2);
    options.signed = true;
    options.links = true;
    options.bookmark = true;
    let plain = write(&tmp.path().join("doc.pdf"), &options);
    let locked = encrypt(&q, &plain, "cifrado.pdf", "clave", "duena", &[]);
    let op = add(vec![(
        2,
        Mark::Note {
            at: [10.0, 10.0],
            text: "nota".to_owned(),
            color: YELLOW,
        },
    )]);
    assert_eq!(
        exec(&q, &op, &locked, None).unwrap_err().code,
        ErrorCode::Password
    );
    let outcome = exec(&q, &op, &locked, Some("clave")).unwrap();
    let out = output(&outcome);
    assert!(try_read(out, None).is_none());
    let seen = try_read(out, Some("clave")).unwrap();
    assert!(seen.encrypted);
    // Los mismos enlaces que la entrada.
    assert_eq!(seen.links, try_read(&plain, None).unwrap().links);
    assert!(outcome.notices.iter().any(|n| n.contains("firma")));
    let all = list_annotations(&q, out, Some("clave"), &ctx()).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].id.page, 2);
    assert_eq!(
        list_annotations(&q, out, None, &ctx()).unwrap_err().code,
        ErrorCode::Password
    );

    let token = CancelToken::new();
    token.cancel();
    let error = exec_with(&q, &op, &plain, None, &JobCtx::for_test(token)).unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
}

// --- Las líneas de texto -----------------------------------------------------------------------

/// Dos líneas de texto que se ven derechas con el giro pedido.
fn written(dir: &Path, rotate: i64) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let font = d.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    // La matriz que deja el texto derecho al girar la página, en un CropBox desplazado.
    let matrix = match rotate {
        90 => "0 1 -1 0",
        180 => "-1 0 0 -1",
        270 => "0 -1 1 0",
        _ => "1 0 0 1",
    };
    let at = |vx: i64, vy: i64| match rotate {
        90 => (30 + vy, 40 + vx),
        180 => (370 - vx, 40 + vy),
        270 => (370 - vy, 460 - vx),
        _ => (30 + vx, 460 - vy),
    };
    let ((ax, ay), (bx, by)) = (at(50, 80), at(50, 140));
    let content = format!(
        "BT /F1 20 Tf {matrix} {ax} {ay} Tm (Hola mundo) Tj {matrix} {bx} {by} Tm (Adios) Tj ET"
    );
    let content = d.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let page = d.add_object(dictionary! {
        "Type" => "Page", "Parent" => tree, "Contents" => content,
        "MediaBox" => rect_object([0, 0, 400, 500]), "CropBox" => rect_object([30, 40, 370, 460]),
        "Rotate" => rotate,
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    });
    d.objects.insert(
        tree,
        dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] }.into(),
    );
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    d.trailer.set("Root", catalog);
    let path = dir.join("texto.pdf");
    d.save(&path).unwrap();
    path
}

#[test]
fn text_lines_follow_what_is_seen_and_highlight_keeps_it_legible() {
    let q = qpdf_or_skip!();
    for rotate in [0, 90, 180, 270] {
        let tmp = dir();
        let input = written(tmp.path(), rotate);
        let views = page_views(&q, &input, None, &ctx()).unwrap();
        assert_eq!(views.pages(), 1);
        let lines = page_text_lines(pdfium(), &input, None, &views, 1, &ctx()).unwrap();

        let words: Vec<usize> = lines.iter().map(Vec::len).collect();
        assert_eq!(words, [2, 1], "giro {rotate}: {lines:?}");
        let first = lines[0][0];
        assert!((first.x - 50.0).abs() < 2.0, "giro {rotate}: {first:?}");
        assert!(
            first.y < 66.0 && first.y + first.h > 80.0,
            "giro {rotate}: {first:?}"
        );
        assert!(lines[0][1].x > first.x + first.w, "giro {rotate}");
        assert!(lines[1][0].y > first.y + first.h, "giro {rotate}");

        let before = painted(&shot(&input)).unwrap();
        let rects: Vec<Box2> = lines.iter().map(|l| l[0]).collect();
        let outcome = exec(
            &q,
            &add(vec![(
                1,
                Mark::Highlight {
                    rects,
                    color: YELLOW,
                },
            )]),
            &input,
            None,
        )
        .unwrap();
        let image = shot(output(&outcome));
        let dark = image
            .pixels()
            .filter(|p| p.0[0] < 90 && p.0[1] < 90 && p.0[2] < 90)
            .count();
        assert!(dark > 200, "giro {rotate}: el texto ya no se lee ({dark})");
        let after = painted(&image).unwrap();
        assert!(
            after[0] <= before[0] && after[3] >= before[3],
            "giro {rotate}"
        );
    }
    let tmp = dir();
    let input = written(tmp.path(), 0);
    let views = page_views(&q, &input, None, &ctx()).unwrap();
    for page in [0, 2] {
        let error = page_text_lines(pdfium(), &input, None, &views, page, &ctx()).unwrap_err();
        assert_eq!(error.code, ErrorCode::Unsupported);
    }
}

#[test]
fn debug_never_prints_what_was_written() {
    let mark = Mark::Note {
        at: [1.0, 2.0],
        text: "SECRETO-TEXTO".to_owned(),
        color: YELLOW,
    };
    let annotation = Annotation { page: 1, mark };
    let existing = Existing {
        id: AnnotationRef {
            page: 1,
            index: 0,
            key: "k".to_owned(),
        },
        kind: "note",
        at: area(0.0, 0.0, 1.0, 1.0),
        text: "SECRETO-TEXTO".to_owned(),
        reply: false,
        pages: vec![1],
    };
    let op = DocOp::Annotate {
        add: vec![annotation.clone()],
        remove: vec![],
    };
    for printed in [
        format!("{annotation:?}"),
        format!("{existing:?}"),
        format!("{op:?}"),
    ] {
        assert!(!printed.contains("SECRETO"), "{printed}");
    }
}
