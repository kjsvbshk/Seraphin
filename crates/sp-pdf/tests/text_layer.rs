//! Capa de texto invisible sobre un PDF: geometría (`/Rotate`, `CropBox`), conservación del
//! original y casos que se rechazan. La capa de cada test se construye con lopdf.
#![allow(clippy::unwrap_used)]

use sp_examples::Role;
use std::path::{Path, PathBuf};

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use sp_core::{ErrorCode, SpResult};
use sp_pdf::{
    LayeredPdf, OCR_PROTECTED, PdfService, Rect, TextLayer, add_text_layers,
    check_layer_input_size, layer_matrix, test_service,
};

const DAMAGED: &str = "No se pudo añadir la capa de texto a este PDF.";
const MEDIA: [f32; 4] = [0.0, 0.0, 600.0, 800.0];
/// Desplazada: 400 x 600 puntos.
const CROP: [f32; 4] = [50.0, 70.0, 450.0, 670.0];

fn reals(r: [f32; 4]) -> Object {
    Object::Array(r.iter().map(|v| Object::Real(*v)).collect())
}

fn bytes(doc: &mut Document) -> Vec<u8> {
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn helvetica(doc: &mut Document) -> ObjectId {
    doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    })
}

fn finish(
    mut doc: Document,
    pages_id: ObjectId,
    kids: Vec<ObjectId>,
    extra: Dictionary,
) -> Document {
    let count = kids.len() as i64;
    let mut pages = extra;
    pages.set("Type", "Pages");
    pages.set(
        "Kids",
        kids.into_iter().map(Object::Reference).collect::<Vec<_>>(),
    );
    pages.set("Count", count);
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc
}

/// Lo que devuelve Tesseract: una página del tamaño de la imagen derecha con texto invisible
/// (`word`) cerca de arriba a la izquierda. Fuente y recursos indirectos, como los suyos.
fn layer_pdf(width: f32, height: f32, word: &str) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font = helvetica(&mut doc);
    let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
    let content = format!(
        "BT 3 Tr /F1 24 Tf {} {} Td ({word}) Tj ET",
        width * 0.2,
        height - 60.0
    );
    let content = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => content,
        "Resources" => resources, "MediaBox" => reals([0.0, 0.0, width, height]),
    });
    bytes(&mut finish(doc, pages_id, vec![page], Dictionary::new()))
}

fn layer(page: usize, width: f32, height: f32, rotation: u16) -> TextLayer {
    TextLayer {
        page,
        pdf: layer_pdf(width, height, "aguja"),
        rotation,
    }
}

/// Una página con `content`, recortada a [`CROP`] y girada `rotate`.
fn base_pdf(rotate: i64, content: &str) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let content = doc.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => content,
        "Resources" => dictionary! {},
        "MediaBox" => reals(MEDIA), "CropBox" => reals(CROP), "Rotate" => rotate,
    });
    bytes(&mut finish(doc, pages_id, vec![page], Dictionary::new()))
}

struct Files {
    _dir: tempfile::TempDir,
    input: PathBuf,
    output: PathBuf,
}

fn apply(input: &[u8], layers: &[TextLayer]) -> (Files, SpResult<()>) {
    let dir = tempfile::tempdir().unwrap();
    let files = Files {
        input: dir.path().join("in.pdf"),
        output: dir.path().join("out.pdf"),
        _dir: dir,
    };
    std::fs::write(&files.input, input).unwrap();
    let mut out = Vec::new();
    let result = add_text_layers(&files.input, layers, &mut out);
    std::fs::write(&files.output, out).unwrap();
    assert_eq!(
        std::fs::read(&files.input).unwrap(),
        input,
        "el original no cambia"
    );
    (files, result)
}

/// Caja de los glifos de `aguja`.
fn word_box(service: &PdfService, path: &Path, page: usize) -> Rect {
    let content = service
        .open(path, None)
        .unwrap()
        .extract_page(page)
        .unwrap();
    let glyphs: Vec<_> = content
        .glyphs
        .iter()
        .filter(|g| !g.ch.is_whitespace())
        .collect();
    let text: Vec<char> = glyphs.iter().map(|g| g.ch).collect();
    let start = text
        .windows(5)
        .position(|w| w.iter().collect::<String>() == "aguja")
        .unwrap_or_else(|| panic!("sin «aguja»: {text:?}"));
    glyphs[start..start + 5]
        .iter()
        .map(|g| g.bbox)
        .reduce(|a, b| a.union(&b))
        .unwrap()
}

/// Dónde se ve, en la página visible, la caja `r` de la imagen derecha (`w` x `h`) a la que se
/// llegó girando la visible `rotation` grados en horario.
fn visible_box(r: Rect, w: f32, h: f32, rotation: u16) -> Rect {
    let rect = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
    match rotation {
        90 => rect(r.y0, w - r.x1, r.y1, w - r.x0),
        180 => rect(w - r.x1, h - r.y1, w - r.x0, h - r.y0),
        270 => rect(h - r.y1, r.x0, h - r.y0, r.x1),
        _ => r,
    }
}

fn center(r: Rect) -> (f32, f32) {
    ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)
}

/// Añade la capa a una página con `content` y comprueba que `aguja` cae donde se ve. `scale`:
/// cuánto mayor que la página es la de la capa.
fn assert_lands(
    service: &PdfService,
    page_rotate: i64,
    ocr_rotation: u16,
    content: &str,
    scale: f32,
) {
    let (vw, vh) = if page_rotate % 180 == 0 {
        (400.0, 600.0)
    } else {
        (600.0, 400.0)
    };
    let (w, h) = if ocr_rotation.is_multiple_of(180) {
        (vw, vh)
    } else {
        (vh, vw)
    };
    let one = layer(0, w * scale, h * scale, ocr_rotation);
    let dir = tempfile::tempdir().unwrap();
    let layer_file = dir.path().join("capa.pdf");
    std::fs::write(&layer_file, &one.pdf).unwrap();
    let r = word_box(service, &layer_file, 0);
    let in_layer = Rect {
        x0: r.x0 / scale,
        y0: r.y0 / scale,
        x1: r.x1 / scale,
        y1: r.y1 / scale,
    };

    let (files, result) = apply(&base_pdf(page_rotate, content), &[one]);
    result.unwrap();

    let doc = service.open(&files.output, None).unwrap();
    assert_eq!(doc.page_size_pt(0), (vw, vh));
    let got = word_box(service, &files.output, 0);
    let want = visible_box(in_layer, w, h, ocr_rotation);
    // Se comparan los centros de las cajas.
    let (gx, gy) = center(got);
    let (wx, wy) = center(want);
    let tolerance = 2.0;
    assert!(
        (gx - wx).abs() <= tolerance && (gy - wy).abs() <= tolerance,
        "rotate {page_rotate} ocr {ocr_rotation} {content:?}: {got:?} en vez de {want:?}"
    );
}

#[test]
fn layer_matrix_turns_and_shifts() {
    let a4 = [0.0, 0.0, 595.0, 842.0];
    assert_eq!(
        layer_matrix(a4, 0, 0, 595.0, 842.0),
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
    );
    assert_eq!(
        layer_matrix([10.0, 20.0, 605.0, 862.0], 0, 0, 595.0, 842.0),
        [1.0, 0.0, 0.0, 1.0, 10.0, 20.0]
    );
    assert_eq!(
        layer_matrix(a4, 90, 0, 842.0, 595.0),
        [0.0, 1.0, -1.0, 0.0, 595.0, 0.0]
    );
    assert_eq!(
        layer_matrix(a4, 0, 180, 595.0, 842.0),
        [-1.0, 0.0, 0.0, -1.0, 595.0, 842.0]
    );
    assert_eq!(
        layer_matrix(a4, 90, 270, 595.0, 842.0),
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
    );
    assert_eq!(
        layer_matrix(a4, 270, 0, 842.0, 595.0),
        [0.0, -1.0, 1.0, 0.0, 0.0, 842.0]
    );
}

#[test]
fn the_word_lands_where_it_was_seen_for_every_rotation() {
    let service = test_service();
    for page_rotate in [0, 90, 180, 270] {
        for ocr_rotation in [0, 90, 180, 270] {
            assert_lands(
                &service,
                page_rotate,
                ocr_rotation,
                "0.5 g 60 80 50 50 re f",
                1.0,
            );
        }
    }
}

#[test]
fn a_layer_of_another_size_is_stretched_to_the_visible_page() {
    let service = test_service();
    assert_lands(&service, 0, 0, "", 2.0);
    assert_lands(&service, 90, 0, "", 0.5);
}

#[test]
fn whatever_state_the_original_content_leaves_does_not_move_the_layer() {
    let service = test_service();
    for content in [
        // Matriz y recorte sin `Q`.
        "q 2 0 0 2 50 50 cm 0 0 1 1 re W n",
        "3 0 0 3 100 100 cm q",
        // Una `Q` de más y un texto sin cerrar.
        "Q Q 0.1 0 0 0.1 0 0 cm",
        "BT 5 0 0 5 9 9 Tm",
    ] {
        assert_lands(&service, 0, 0, content, 1.0);
        assert_lands(&service, 90, 0, content, 1.0);
    }
}

/// Dos páginas que comparten un diccionario de recursos heredado de `/Pages` (con una imagen, una
/// fuente y un XObject que ya se llama `SpOcr`), con el contenido de la primera en un array
/// indirecto; además un enlace y un marcador.
fn rich_pdf() -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font = helvetica(&mut doc);
    let image = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 2, "Height" => 2,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        },
        vec![0, 255, 128, 64],
    ));
    let taken = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => reals([0.0, 0.0, 10.0, 10.0]),
        },
        b"0 g 0 0 10 10 re f".to_vec(),
    ));
    let resources = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font },
        "XObject" => dictionary! { "Im" => image, "SpOcr" => taken },
    });
    let mut stream =
        |text: &str| doc.add_object(Stream::new(Dictionary::new(), text.as_bytes().to_vec()));
    let first = stream("q 200 0 0 200 20 20 cm /Im Do Q q 1 0 0 1 300 300 cm /SpOcr Do Q");
    let second = stream("BT /F1 12 Tf 20 700 Td (Texto original) Tj ET");
    let other = stream("BT /F1 12 Tf 20 700 Td (Segunda hoja) Tj ET");
    let contents = doc.add_object(vec![first.into(), second.into()]);
    let page = doc.new_object_id();
    let page2 = doc.new_object_id();
    let link = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Link", "Rect" => reals([20.0, 690.0, 200.0, 712.0]),
        "Dest" => vec![page2.into(), "Fit".into()],
    });
    doc.objects.insert(
        page,
        dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => contents,
            "Annots" => vec![link.into()],
        }
        .into(),
    );
    doc.objects.insert(
        page2,
        dictionary! { "Type" => "Page", "Parent" => pages_id, "Contents" => other }.into(),
    );
    let mut doc = finish(
        doc,
        pages_id,
        vec![page, page2],
        dictionary! { "Resources" => resources, "MediaBox" => reals(MEDIA) },
    );
    let outlines = doc.new_object_id();
    let item = doc.add_object(dictionary! {
        "Title" => Object::string_literal("Inicio"), "Parent" => outlines,
        "Dest" => vec![page.into(), "Fit".into()],
    });
    doc.objects.insert(
        outlines,
        dictionary! { "Type" => "Outlines", "First" => item, "Last" => item, "Count" => 1 }.into(),
    );
    doc.catalog_mut().unwrap().set("Outlines", outlines);
    bytes(&mut doc)
}

#[test]
fn the_original_is_kept_and_only_the_chosen_page_gets_the_layer() {
    let service = test_service();
    let input = rich_pdf();

    let (files, result) = apply(&input, &[layer(0, 600.0, 800.0, 0)]);
    result.unwrap();

    let before = Document::load_mem(&input).unwrap();
    let after = Document::load(&files.output).unwrap();
    // Ningún objeto del original desaparece ni cambia, salvo el diccionario de la página con capa.
    let first_page = before.get_pages()[&1];
    for (id, object) in &before.objects {
        // El xref en flujo del original se sustituye al guardar.
        if object.type_name().is_ok_and(|t| t == b"XRef") {
            continue;
        }
        let new = after
            .objects
            .get(id)
            .unwrap_or_else(|| panic!("falta {id:?}: {object:?}"));
        if *id == first_page {
            let (old, new) = (object.as_dict().unwrap(), new.as_dict().unwrap());
            assert_eq!(
                format!("{:?}", old.get(b"Annots").unwrap()),
                format!("{:?}", new.get(b"Annots").unwrap())
            );
            continue;
        }
        match object {
            Object::Stream(s) => {
                let new = new.as_stream().unwrap();
                assert_eq!(s.content, new.content, "{id:?}");
                assert_eq!(
                    format!("{:?}", s.dict.get(b"Filter").ok()),
                    format!("{:?}", new.dict.get(b"Filter").ok())
                );
            }
            Object::Dictionary(d) => {
                assert_eq!(d.len(), new.as_dict().unwrap().len(), "{id:?}");
            }
            _ => {}
        }
    }
    assert!(after.catalog().unwrap().has(b"Outlines"));
    // La segunda página sigue heredando sus recursos y no gana la capa.
    let pages = after.get_pages();
    let second = after.get_dictionary(pages[&2]).unwrap();
    assert!(!second.has(b"Resources"));
    // La capa usa un nombre libre.
    let first = after.get_dictionary(pages[&1]).unwrap();
    let resources = first.get(b"Resources").unwrap().as_dict().unwrap();
    let xobjects = resources.get(b"XObject").unwrap().as_dict().unwrap();
    assert!(xobjects.has(b"Im") && xobjects.has(b"SpOcr") && xobjects.has(b"SpOcr1"));

    let old = service.open(&files.input, None).unwrap();
    let new = service.open(&files.output, None).unwrap();
    assert_eq!(new.page_count(), 2);
    for i in 0..2 {
        // La capa es invisible.
        assert!(
            old.render_page(i, 600).unwrap() == new.render_page(i, 600).unwrap(),
            "{i}"
        );
    }
    let text = new.page_text(0).unwrap();
    assert!(
        text.contains("aguja") && text.contains("Texto original"),
        "{text}"
    );
    assert!(!new.page_text(1).unwrap().contains("aguja"));
    assert!(!new.is_encrypted());
}

#[test]
fn object_streams_and_a_cross_reference_stream_survive_the_rewrite() {
    let service = test_service();
    let mut doc = Document::load_mem(&rich_pdf()).unwrap();
    let mut input = Vec::new();
    doc.save_modern(&mut input).unwrap();

    let (files, result) = apply(&input, &[layer(1, 600.0, 800.0, 0)]);
    result.unwrap();

    let old = service.open(&files.input, None).unwrap();
    let new = service.open(&files.output, None).unwrap();
    assert_eq!(new.page_count(), 2);
    for i in 0..2 {
        assert!(
            old.render_page(i, 600).unwrap() == new.render_page(i, 600).unwrap(),
            "{i}"
        );
    }
    let after = Document::load(&files.output).unwrap();
    assert!(after.catalog().unwrap().has(b"Outlines"));
    let text = new.page_text(1).unwrap();
    assert!(
        text.contains("aguja") && text.contains("Segunda hoja"),
        "{text}"
    );
}

#[test]
fn a_page_object_used_twice_gets_the_layer_once() {
    let service = test_service();
    let mut doc = Document::load_mem(&base_pdf(0, "0 g 60 80 50 50 re f")).unwrap();
    let page = doc.get_pages()[&1];
    let root = doc
        .catalog()
        .unwrap()
        .get(b"Pages")
        .unwrap()
        .as_reference()
        .unwrap();
    let pages = doc.get_object_mut(root).unwrap().as_dict_mut().unwrap();
    pages.set("Kids", vec![page.into(), page.into()]);
    pages.set("Count", 2);
    let input = bytes(&mut doc);
    // lopdf puede no recorrer dos veces la misma página: entonces la segunda capa no existe.
    let listed = Document::load_mem(&input).unwrap().get_pages().len();
    let layers: Vec<TextLayer> = (0..listed).map(|i| layer(i, 400.0, 600.0, 0)).collect();

    let (files, result) = apply(&input, &layers);
    result.unwrap();

    let new = service.open(&files.output, None).unwrap();
    // `page_text` se ciñe a un rectángulo sin el desplazamiento del CropBox: se mira glifo a
    // glifo. Una sola capa: un solo «aguja».
    let text: String = new
        .extract_page(0)
        .unwrap()
        .glyphs
        .iter()
        .map(|g| g.ch)
        .collect();
    assert_eq!(text.matches("aguja").count(), 1, "{text}");
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name),
    )
    .unwrap()
}

#[test]
fn encrypted_pdfs_are_rejected() {
    for name in ["protegido-123.pdf", "solo-propietario.pdf"] {
        let (files, result) = apply(&fixture(name), &[layer(0, 595.0, 842.0, 0)]);
        let err = result.unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported, "{name}");
        assert!(err.user_detail);
        assert_eq!(err.detail.as_deref(), Some(OCR_PROTECTED));
        assert_eq!(std::fs::metadata(&files.output).unwrap().len(), 0);
    }
}

fn assert_damaged(result: SpResult<()>) {
    let err = result.unwrap_err();
    assert_eq!(err.code, ErrorCode::CorruptPdf, "{err:?}");
    assert!(err.user_detail);
    assert_eq!(err.detail.as_deref(), Some(DAMAGED));
}

#[test]
fn what_cannot_be_rewritten_faithfully_is_rejected() {
    let one = [layer(0, 400.0, 600.0, 0)];
    // No es un PDF.
    assert_damaged(apply(b"no soy un PDF", &one).1);
    // Un objeto que la tabla promete no se puede leer: reescribir lo perdería.
    let good = base_pdf(0, "0 0 10 10 re f");
    let at = good.windows(8).position(|w| w == b"\n2 0 obj").unwrap() + 1;
    let mut broken = good.clone();
    broken[at..at + 7].copy_from_slice(b"%%%%%%%");
    assert_damaged(apply(&broken, &one).1);
    // Página que no existe, o una capa que no es un PDF.
    assert_damaged(apply(&good, &[layer(5, 400.0, 600.0, 0)]).1);
    let junk = TextLayer {
        page: 0,
        pdf: b"x".to_vec(),
        rotation: 0,
    };
    assert_damaged(apply(&good, &[junk]).1);
}

/// PDF escrito a mano, con su tabla xref correcta: `content` es el objeto 4 tal cual.
fn hand_pdf(content: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R >>".to_owned(),
        content.to_owned(),
    ];
    let mut out = String::from("%PDF-1.5\n");
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str("xref\n0 5\n0000000000 65535 f \n");
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Root 1 0 R /Size 5 >>\nstartxref\n{xref}\n%%EOF\n"
    ));
    out.into_bytes()
}

#[test]
fn a_stream_whose_data_lopdf_cannot_delimit_is_rejected() {
    let one = [layer(0, 600.0, 800.0, 0)];
    // El de control se acepta.
    let good = "<< /Length 14 >>\nstream\n0 0 10 10 re f\nendstream";
    apply(&hand_pdf(good), &one).1.unwrap();
    for content in [
        // Sin /Length.
        "<< >>\nstream\n0 0 10 10 re f\nendstream",
        // /Length a un objeto que no existe.
        "<< /Length 99 0 R >>\nstream\n0 0 10 10 re f\nendstream",
        // /Length real que pasa del final del archivo.
        "<< /Length 9999. >>\nstream\n0 0 10 10 re f\nendstream",
        // Sin fin de línea tras `stream`: lopdf lo toma por un diccionario.
        "<< /Length 29 /Filter /ASCIIHexDecode >>\nstream30203020313020313020726520660a>\nendstream",
    ] {
        let (files, result) = apply(&hand_pdf(content), &one);
        assert_damaged(result);
        assert_eq!(
            std::fs::metadata(&files.output).unwrap().len(),
            0,
            "{content}"
        );
    }
    // Un flujo vacío de verdad no es una pérdida.
    let empty = "<< /Length 0 >>\nstream\n\nendstream";
    apply(&hand_pdf(empty), &one).1.unwrap();
}

#[test]
fn a_metadata_or_embedded_file_stream_read_as_a_bare_dictionary_is_rejected() {
    // Sin fin de línea tras `stream`: lopdf se queda con el diccionario. Sin `/Filter` solo el
    // tipo delata que ahí iban datos.
    for kind in ["Metadata", "EmbeddedFile"] {
        let input = hand_pdf(&format!(
            "<< /Type /{kind} /Length 14 >>\nstream0 0 10 10 re f\nendstream"
        ));
        let (files, result) = apply(&input, &[layer(0, 400.0, 600.0, 0)]);
        assert_damaged(result);
        assert_eq!(std::fs::metadata(&files.output).unwrap().len(), 0, "{kind}");
    }
}

#[test]
fn a_reconstructed_cross_reference_table_is_rejected() {
    let good = hand_pdf("<< /Length 14 >>\nstream\n0 0 10 10 re f\nendstream");
    let at = good.windows(5).position(|w| w == b"xref\n").unwrap();
    let mut broken = good[..at].to_vec();
    broken.extend_from_slice(b"trailer\n<< /Root 1 0 R /Size 5 >>\n%%EOF\n");
    assert_damaged(apply(&broken, &[layer(0, 600.0, 800.0, 0)]).1);
}

#[test]
fn a_page_count_unlike_pdfiums_is_rejected_on_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.pdf");
    std::fs::write(&path, base_pdf(0, "")).unwrap();
    assert_eq!(LayeredPdf::load(&path, Some(1)).map(drop), Ok(()));
    assert_damaged(LayeredPdf::load(&path, Some(2)).map(drop));
}

#[test]
fn form_info_and_metadata_survive() {
    let mut doc = Document::load_mem(&base_pdf(0, "")).unwrap();
    let field = doc.add_object(dictionary! {
        "FT" => "Tx", "T" => Object::string_literal("nombre"),
        "V" => Object::string_literal("Ana"),
    });
    let form = doc.add_object(dictionary! { "Fields" => vec![field.into()] });
    let xmp = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>".to_vec();
    let metadata = doc.add_object(Stream::new(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        xmp.clone(),
    ));
    let info = doc.add_object(dictionary! { "Title" => Object::string_literal("Contrato") });
    let catalog = doc.catalog_mut().unwrap();
    catalog.set("AcroForm", form);
    catalog.set("Metadata", metadata);
    doc.trailer.set("Info", info);
    let input = bytes(&mut doc);

    let (files, result) = apply(&input, &[layer(0, 400.0, 600.0, 0)]);
    result.unwrap();

    let after = Document::load(&files.output).unwrap();
    let catalog = after.catalog().unwrap();
    let deref = |dict: &Dictionary, key: &[u8]| {
        let value = dict.get(key).unwrap();
        after.dereference(value).unwrap().1.clone()
    };
    let form = deref(catalog, b"AcroForm");
    let fields = form.as_dict().unwrap().get(b"Fields").unwrap();
    let field = fields.as_array().unwrap()[0].as_reference().unwrap();
    let value = after.get_dictionary(field).unwrap().get(b"V").unwrap();
    assert_eq!(value.as_str().unwrap(), b"Ana");
    assert_eq!(
        deref(catalog, b"Metadata").as_stream().unwrap().content,
        xmp
    );
    let info = deref(&after.trailer, b"Info");
    let title = info.as_dict().unwrap().get(b"Title").unwrap();
    assert_eq!(title.as_str().unwrap(), b"Contrato");
}

fn signed(form: impl FnOnce(&mut Document) -> Dictionary) -> bool {
    let mut doc = Document::load_mem(&base_pdf(0, "")).unwrap();
    let form = form(&mut doc);
    let form = doc.add_object(form);
    doc.catalog_mut().unwrap().set("AcroForm", form);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.pdf");
    std::fs::write(&path, bytes(&mut doc)).unwrap();
    LayeredPdf::load(&path, None).unwrap().is_signed()
}

#[test]
fn signatures_are_detected() {
    // La marca del formulario.
    assert!(signed(
        |_| dictionary! { "SigFlags" => 3, "Fields" => Vec::<Object>::new() }
    ));
    // Un campo de firma relleno, con el tipo heredado del padre.
    assert!(signed(|doc| {
        let value = doc.add_object(dictionary! { "Type" => "Sig" });
        let kid = doc.add_object(dictionary! { "V" => value });
        let parent = doc.add_object(dictionary! { "FT" => "Sig", "Kids" => vec![kid.into()] });
        dictionary! { "Fields" => vec![parent.into()] }
    }));
    // Un hueco de firma sin firmar, y un campo de texto relleno.
    assert!(!signed(|doc| {
        let blank = doc.add_object(dictionary! { "FT" => "Sig" });
        let text = doc.add_object(dictionary! {
            "FT" => "Tx", "V" => Object::string_literal("x"),
        });
        dictionary! { "SigFlags" => 0, "Fields" => vec![blank.into(), text.into()] }
    }));
}

#[test]
fn inherited_rotate_and_crop_box_are_honoured() {
    let service = test_service();
    for rotate in [0, 90, 180, 270] {
        let mut doc = Document::load_mem(&base_pdf(0, "")).unwrap();
        let page = doc.get_pages()[&1];
        let dict = doc.get_object_mut(page).unwrap().as_dict_mut().unwrap();
        dict.remove(b"CropBox");
        dict.remove(b"Rotate");
        dict.remove(b"MediaBox");
        let root = dict.get(b"Parent").unwrap().as_reference().unwrap();
        let pages = doc.get_object_mut(root).unwrap().as_dict_mut().unwrap();
        pages.set("MediaBox", reals(MEDIA));
        pages.set("CropBox", reals(CROP));
        pages.set("Rotate", rotate);

        let (vw, vh) = if rotate % 180 == 0 {
            (400.0, 600.0)
        } else {
            (600.0, 400.0)
        };
        let one = layer(0, vw, vh, 0);
        let dir = tempfile::tempdir().unwrap();
        let layer_file = dir.path().join("capa.pdf");
        std::fs::write(&layer_file, &one.pdf).unwrap();
        let want = center(word_box(&service, &layer_file, 0));

        let (files, result) = apply(&bytes(&mut doc), &[one]);
        result.unwrap();

        let out = service.open(&files.output, None).unwrap();
        assert_eq!(out.page_size_pt(0), (vw, vh));
        let got = center(word_box(&service, &files.output, 0));
        assert!(
            (got.0 - want.0).abs() <= 2.0 && (got.1 - want.1).abs() <= 2.0,
            "{rotate}: {got:?} en vez de {want:?}"
        );
    }
}

#[test]
fn a_compressed_text_heavy_pdf_does_not_grow() {
    sp_examples::skip_unless!(Role::Manual);
    let input = std::fs::read(sp_examples::get(Role::Manual)).unwrap();

    let (files, result) = apply(&input, &[layer(0, 595.0, 842.0, 0)]);
    result.unwrap();

    let out = std::fs::metadata(&files.output).unwrap().len();
    eprintln!("{} -> {out}", input.len());
    assert!(out as f64 <= input.len() as f64 * 1.05 + 20_480.0, "{out}");
}

#[test]
fn inputs_over_512_mib_are_too_large() {
    assert!(check_layer_input_size(512 << 20).is_ok());
    let err = check_layer_input_size((512 << 20) + 1).unwrap_err();
    assert_eq!(err.code, ErrorCode::TooLarge);
}

#[test]
fn the_layer_debug_output_never_shows_its_content() {
    let debug = format!("{:?}", layer(3, 400.0, 600.0, 90));
    assert!(debug.contains("page: 3"), "{debug}");
    assert!(debug.len() < 100, "{debug}");
}
