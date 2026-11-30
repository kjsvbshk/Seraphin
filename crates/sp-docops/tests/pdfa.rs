//! Convertir a PDF/A-2b contra el `qpdf.exe` real, validando cada salida con veraPDF (si está:
//! `scripts/fetch-verapdf.ps1`; con `SP_REQUIRE_VERAPDF=1` su ausencia es un fallo).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use sp_core::{ErrorCode, JobOutcome, SpResult};
use sp_docops::DocOp;
use sp_organize::Qpdf;

const ARIAL: &str = r"C:\Windows\Fonts\arial.ttf";

fn pdfa(q: &Qpdf, input: &Path) -> SpResult<JobOutcome> {
    exec(q, &DocOp::PdfA, input, None)
}

/// La salida pasa veraPDF como PDF/A-2b (si veraPDF está).
fn assert_valid(path: &Path) {
    if let Some(v) = verapdf()
        && let Err(failed) = validate_2b(&v, path)
    {
        panic!("{} no es PDF/A-2b:\n{failed}", name(path));
    }
}

/// El original no es PDF/A: así se sabe que veraPDF distingue (control de la prueba).
fn assert_not_pdfa(path: &Path) {
    if let Some(v) = verapdf() {
        assert!(
            validate_2b(&v, path).is_err(),
            "{} ya era PDF/A-2b",
            name(path)
        );
    }
}

/// La mayor diferencia (media de un cuadro de 8×8, sobre 255) entre las primeras `pages` páginas
/// de `a` y `b` dibujadas a 500 px de lado largo.
fn worst_difference(a: &Path, b: &Path, pages: usize) -> u32 {
    let (a, b) = (
        pdfium().open(a, None).unwrap(),
        pdfium().open(b, None).unwrap(),
    );
    assert_eq!(a.page_count(), b.page_count());
    let mut worst = 0;
    for page in 0..a.page_count().min(pages) {
        let (w, h) = a.page_size_pt(page);
        assert_eq!(b.page_size_pt(page), (w, h));
        let side = (w * 500.0 / w.max(h)).round() as u32;
        let (x, y) = (
            a.render_page(page, side).unwrap(),
            b.render_page(page, side).unwrap(),
        );
        assert_eq!(x.dimensions(), y.dimensions());
        let (width, height) = x.dimensions();
        for top in (0..height).step_by(8) {
            for left in (0..width).step_by(8) {
                let mut sums = [[0u32; 3]; 2];
                let mut count = 0;
                for yy in top..(top + 8).min(height) {
                    for xx in left..(left + 8).min(width) {
                        for (sum, image) in sums.iter_mut().zip([&x, &y]) {
                            for (total, &v) in sum.iter_mut().zip(&image.get_pixel(xx, yy).0[..3]) {
                                *total += u32::from(v);
                            }
                        }
                        count += 1;
                    }
                }
                for (p, q) in sums[0].iter().zip(sums[1]) {
                    worst = worst.max(p.abs_diff(q) / count);
                }
            }
        }
    }
    worst
}

/// El error de la operación: tiene que ser un rechazo con un texto para el usuario.
fn refusal(result: SpResult<JobOutcome>) -> String {
    let e = result.unwrap_err();
    assert_eq!(e.code, ErrorCode::Unsupported, "{e:?}");
    assert!(e.user_detail, "sin texto para el usuario: {e:?}");
    e.detail.unwrap()
}

/// Un PDF de una página de 300×300 con `content` y `resources`; `tweak` ajusta el resto.
fn build(
    path: &Path,
    content: &str,
    resources: Dictionary,
    tweak: impl FnOnce(&mut Document, ObjectId, &mut Dictionary),
) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let page = d.new_object_id();
    let content = d.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    d.objects.insert(
        page,
        dictionary! {
            "Type" => "Page", "Parent" => tree, "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
            "Resources" => resources,
        }
        .into(),
    );
    d.objects.insert(
        tree,
        dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] }.into(),
    );
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => tree };
    tweak(&mut d, page, &mut catalog);
    let catalog = d.add_object(catalog);
    d.trailer.set("Root", catalog);
    d.save(path).unwrap();
    path.to_path_buf()
}

fn page_mut(d: &mut Document, page: ObjectId) -> &mut Dictionary {
    d.get_dictionary_mut(page).unwrap()
}

/// Texto de cada página tal como lo lee PDFium.
fn text(path: &Path) -> Vec<String> {
    read(path, None).text
}

fn utf16(text: &str) -> Object {
    let mut bytes = vec![0xFE, 0xFF];
    bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    Object::String(bytes, lopdf::StringFormat::Hexadecimal)
}

// --- Lo que se arregla -------------------------------------------------------------------------

/// Helvetica sin incrustar (lo que escriben Numerar, Marca de agua y Editar): se incrusta una de
/// métricas compatibles y el texto se sigue leyendo igual.
#[test]
fn standard_font_document_becomes_pdfa() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = write(
        &tmp.path().join("informe.pdf"),
        &Spec {
            links: true,
            bookmark: true,
            ..spec(3)
        },
    );

    assert_not_pdfa(&input);

    let outcome = pdfa(&q, &input).unwrap();

    let out = output(&outcome);
    assert_eq!(name(out), "informe-pdfa.pdf");
    assert_valid(out);
    // Arial en lugar de Helvetica: casi igual (el texto cae en el mismo sitio).
    let worst = worst_difference(&input, out, 3);
    assert!(worst < 40, "diferencia {worst}");
    assert!(
        outcome
            .notices
            .iter()
            .any(|n| n.contains("en lugar de «Helvetica»")),
        "{:?}",
        outcome.notices
    );
    let seen = read(out, None);
    assert_eq!(seen.text, ["pagina1", "pagina2", "pagina3"]);
    assert_eq!(seen.links, ["https://example.invalid/x", "page3"]);
}

/// Lo que dice el diccionario Info sigue ahí y coincide con el XMP.
#[test]
fn keeps_document_information() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("info.pdf");
    write(&input, &spec(1));
    let mut d = Document::load(&input).unwrap();
    let info = d.add_object(dictionary! {
        "Title" => utf16("Año & <informe> «final»"),
        "Author" => utf16("Ana Pérez"),
        "Subject" => Object::string_literal("Pruebas"),
        "Keywords" => Object::string_literal("uno, dos"),
        "Creator" => Object::string_literal("Writer"),
        "CreationDate" => Object::string_literal("D:20240102030405+01'00'"),
        "Company" => Object::string_literal("Propia"),
    });
    d.trailer.set("Info", info);
    d.save(&input).unwrap();

    let outcome = pdfa(&q, &input).unwrap();

    let out = output(&outcome);
    assert_valid(out);
    let d = Document::load(out).unwrap();
    let info = d
        .get_dictionary(d.trailer.get(b"Info").unwrap().as_reference().unwrap())
        .unwrap();
    let get = |key: &[u8]| lopdf::decode_text_string(info.get(key).unwrap()).unwrap();
    assert_eq!(get(b"Title"), "Año & <informe> «final»");
    assert_eq!(get(b"Author"), "Ana Pérez");
    assert_eq!(get(b"CreationDate"), "D:20240102030405+01'00'");
    let catalog = d.catalog().unwrap();
    let metadata = d
        .get_object(catalog.get(b"Metadata").unwrap().as_reference().unwrap())
        .unwrap()
        .as_stream()
        .unwrap();
    let xmp = String::from_utf8(metadata.content.clone()).unwrap();
    assert!(xmp.contains("Año &amp; &lt;informe&gt; «final»"), "{xmp}");
    assert!(xmp.contains("<pdfaid:part>2</pdfaid:part>"), "{xmp}");
    assert!(xmp.contains("2024-01-02T03:04:05+01:00"), "{xmp}");
}

/// Un formulario sin apariencias (`NeedAppearances`): PDFium las dibuja y la fuente se incrusta.
#[test]
fn form_without_appearances_becomes_pdfa() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = write(
        &tmp.path().join("formulario.pdf"),
        &Spec {
            field: Some(Field {
                value: "Ana",
                need_appearances: true,
                drawn: None,
            }),
            ..spec(1)
        },
    );

    let outcome = pdfa(&q, &input).unwrap();

    let out = output(&outcome);
    assert_valid(out);
    assert!(ink_in_field(out) > 20, "el valor del campo no se ve");
}

/// JavaScript, lanzar programas, acciones automáticas y adjuntos: fuera, con aviso.
#[test]
fn removes_scripts_actions_and_attachments() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = write(
        &tmp.path().join("activo.pdf"),
        &Spec {
            attachment: true,
            links: true,
            ..spec(2)
        },
    );
    let mut d = Document::load(&input).unwrap();
    let js = d.add_object(dictionary! {
        "S" => "JavaScript", "JS" => Object::string_literal("app.alert(1)"),
    });
    let first = d.get_pages()[&1];
    let launch = d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Link",
        "Rect" => vec![200.into(), 200.into(), 250.into(), 220.into()],
        "A" => dictionary! { "S" => "Launch", "F" => Object::string_literal("calc.exe") },
    });
    let page = d.get_dictionary_mut(first).unwrap();
    page.set("AA", dictionary! { "O" => js });
    if let Ok(Object::Array(annots)) = page.get_mut(b"Annots") {
        annots.push(launch.into());
    }
    let catalog = d.catalog_mut().unwrap();
    catalog.set("OpenAction", js);
    let names = catalog.get_mut(b"Names").unwrap().as_dict_mut().unwrap();
    names.set(
        "JavaScript",
        dictionary! { "Names" => vec![Object::string_literal("a"), js.into()] },
    );
    d.save(&input).unwrap();

    let outcome = pdfa(&q, &input).unwrap();

    let out = output(&outcome);
    assert_valid(out);
    let notices = outcome.notices.join("\n");
    assert!(notices.contains("adjunt"), "{notices}");
    assert!(notices.contains("JavaScript"), "{notices}");
    let bytes = fs::read(out).unwrap();
    assert!(!contains(&bytes, b"app.alert"), "queda el JavaScript");
    assert!(!contains(&bytes, b"calc.exe"), "queda la acción de lanzar");
    assert!(!contains(&bytes, b"contenido-adjunto"), "queda el adjunto");
    // El enlace web sigue.
    assert!(
        read(out, None)
            .links
            .contains(&"https://example.invalid/x".to_owned())
    );
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Review Focus 5: fuente Type 3.
#[test]
fn type3_font_becomes_pdfa() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = build(
        &tmp.path().join("tipo3.pdf"),
        "BT /T3 24 Tf 20 150 Td (aa) Tj ET",
        Dictionary::new(),
        |d, page, _| {
            let glyph = d.add_object(Stream::new(
                Dictionary::new(),
                b"1000 0 0 0 750 750 d1 0 0 750 750 re f".to_vec(),
            ));
            let font = d.add_object(dictionary! {
                "Type" => "Font", "Subtype" => "Type3",
                "FontBBox" => vec![0.into(), 0.into(), 750.into(), 750.into()],
                "FontMatrix" => vec![0.001.into(), 0.into(), 0.into(), 0.001.into(), 0.into(), 0.into()],
                "CharProcs" => dictionary! { "a" => glyph },
                "Encoding" => dictionary! { "Type" => "Encoding", "Differences" => vec![97.into(), "a".into()] },
                "FirstChar" => 97, "LastChar" => 97, "Widths" => vec![1000.into()],
                "Resources" => Dictionary::new(),
            });
            page_mut(d, page).set(
                "Resources",
                dictionary! { "Font" => dictionary! { "T3" => font } },
            );
        },
    );

    let outcome = pdfa(&q, &input).unwrap();

    assert_valid(output(&outcome));
}

/// Review Focus 5: fuente CID incrustada sin `ToUnicode` ni `CIDToGIDMap`.
#[test]
fn cid_font_without_to_unicode_becomes_pdfa() {
    let q = qpdf_or_skip!();
    let Ok(program) = fs::read(ARIAL) else {
        eprintln!("SKIP: sin Arial");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    // Glifo 36 de Arial = «A».
    let input = build(
        &tmp.path().join("cid.pdf"),
        "BT /C0 24 Tf 20 150 Td <00240024> Tj ET",
        Dictionary::new(),
        |d, page, _| {
            let file = d.add_object(Stream::new(
                dictionary! { "Length1" => i64::try_from(program.len()).unwrap() },
                program,
            ));
            let descriptor = d.add_object(dictionary! {
                "Type" => "FontDescriptor", "FontName" => "ArialMT", "Flags" => 32,
                "FontBBox" => vec![(-665).into(), (-325).into(), 2000.into(), 1006.into()],
                "ItalicAngle" => 0, "Ascent" => 905, "Descent" => -212, "CapHeight" => 716,
                "StemV" => 80, "FontFile2" => file,
            });
            let cid = d.add_object(dictionary! {
                "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "ArialMT",
                "CIDSystemInfo" => dictionary! {
                    "Registry" => Object::string_literal("Adobe"),
                    "Ordering" => Object::string_literal("Identity"), "Supplement" => 0,
                },
                "FontDescriptor" => descriptor,
                "W" => vec![36.into(), vec![667.into()].into()],
            });
            let font = d.add_object(dictionary! {
                "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "ArialMT",
                "Encoding" => "Identity-H", "DescendantFonts" => vec![cid.into()],
            });
            page_mut(d, page).set(
                "Resources",
                dictionary! { "Font" => dictionary! { "C0" => font } },
            );
        },
    );

    let outcome = pdfa(&q, &input).unwrap();

    assert_valid(output(&outcome));
}

/// Review Focus 5: transparencia (PDF/A-2 la admite).
#[test]
fn transparency_becomes_pdfa() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = build(
        &tmp.path().join("transparencia.pdf"),
        "/GS1 gs 1 0 0 rg 20 20 150 150 re f 0 0 1 rg 80 80 150 150 re f",
        dictionary! {
            "ExtGState" => dictionary! {
                "GS1" => dictionary! { "Type" => "ExtGState", "ca" => 0.5, "CA" => 0.5, "BM" => "Multiply" },
            },
        },
        |d, page, _| {
            page_mut(d, page).set("Group", dictionary! { "S" => "Transparency" });
        },
    );

    let outcome = pdfa(&q, &input).unwrap();

    assert_valid(output(&outcome));
}

/// Review Focus 5: anotaciones sin apariencia; las ocultas y las multimedia se quitan con aviso.
#[test]
fn annotations_without_appearance_become_pdfa() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = build(
        &tmp.path().join("notas.pdf"),
        "0 0 1 rg 20 20 50 50 re f",
        Dictionary::new(),
        |d, page, _| {
            let rect = |x: i64| vec![x.into(), 200.into(), (x + 40).into(), 240.into()];
            let note = d.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Text", "Rect" => rect(20),
                "Contents" => Object::string_literal("una nota"), "F" => 4,
            });
            let square = d.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Square", "Rect" => rect(80),
                "C" => vec![1.into(), 0.into(), 0.into()], "F" => 4,
            });
            let hidden = d.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Square", "Rect" => rect(140), "F" => 2,
            });
            let sound = d.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Sound", "Rect" => rect(200),
            });
            let free = d.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "FreeText",
                "Rect" => vec![20.into(), 100.into(), 200.into(), 130.into()],
                "Contents" => Object::string_literal("texto libre"),
                "DA" => Object::string_literal("/Helv 12 Tf 0 g"), "F" => 4,
            });
            let unprinted = d.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Circle", "Rect" => rect(240),
                "C" => vec![0.into(), 1.into(), 0.into()],
            });
            page_mut(d, page).set(
                "Annots",
                vec![
                    note.into(),
                    square.into(),
                    hidden.into(),
                    sound.into(),
                    free.into(),
                    unprinted.into(),
                ],
            );
        },
    );

    let outcome = pdfa(&q, &input).unwrap();

    let out = output(&outcome);
    assert_valid(out);
    assert!(
        outcome
            .notices
            .iter()
            .any(|n| n.contains("anotación oculta")),
        "{:?}",
        outcome.notices
    );
    // La nota, el cuadrado, el texto libre y el círculo siguen, con la apariencia que dibujó
    // PDFium; la oculta y la de sonido no.
    assert_eq!(read(out, None).annotations, 4, "{:?}", outcome.notices);
    assert!(
        !outcome.notices.iter().any(|n| n.contains("sin apariencia")),
        "{:?}",
        outcome.notices
    );
}

/// Un PDF que ya es PDF/A-2b no empeora al convertirlo otra vez.
#[test]
fn converting_twice_stays_valid() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = write(&tmp.path().join("doble.pdf"), &spec(2));
    let first = pdfa(&q, &input).unwrap();
    let first = output(&first).to_path_buf();

    let second = pdfa(&q, &first).unwrap();

    let second = output(&second);
    assert_eq!(name(second), "doble-pdfa-pdfa.pdf");
    assert_valid(second);
    assert_eq!(text(second), text(&first));
    let d = Document::load(second).unwrap();
    let intents = d.catalog().unwrap().get(b"OutputIntents").unwrap();
    let intents = match intents {
        Object::Reference(id) => d.get_object(*id).unwrap().as_array().unwrap(),
        other => other.as_array().unwrap(),
    };
    assert_eq!(intents.len(), 1);
}

/// Una fuente sin incrustar que está en el equipo con el mismo nombre (y licencia que lo
/// permite) se incrusta; con `StandardEncoding` (sin `/Encoding`) los apóstrofos siguen siéndolo.
#[test]
fn system_fonts_are_embedded() {
    let q = qpdf_or_skip!();
    if !Path::new(r"C:\Windows\Fonts\calibri.ttf").is_file() {
        eprintln!("SKIP: sin Calibri");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let calibri = missing_font(&tmp.path().join("calibri.pdf"), "Calibri,Bold");
    let standard = build(
        &tmp.path().join("estandar.pdf"),
        r"BT /F1 14 Tf 20 150 Td (it's `x' \341\273) Tj ET",
        dictionary! { "Font" => dictionary! { "F1" => dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Times-Bold",
        } } },
        |_, _, _| {},
    );

    for input in [calibri, standard] {
        let outcome = pdfa(&q, &input).unwrap();

        let out = output(&outcome);
        assert_valid(out);
        assert_eq!(text(out), text(&input), "{}", name(&input));
    }
}

/// Capas sin nombre y con `/AS`: se arreglan.
#[test]
fn layers_become_pdfa() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = build(
        &tmp.path().join("capas.pdf"),
        "/OC /L0 BDC 0 0 1 rg 20 20 50 50 re f EMC",
        Dictionary::new(),
        |d, page, catalog| {
            let layer = d.add_object(
                dictionary! { "Type" => "OCG", "Name" => Object::string_literal("Capa") },
            );
            page_mut(d, page).set(
                "Resources",
                dictionary! { "Properties" => dictionary! { "L0" => layer } },
            );
            catalog.set(
                "OCProperties",
                dictionary! {
                    "OCGs" => vec![layer.into()],
                    "D" => dictionary! {
                        "ON" => vec![layer.into()],
                        "AS" => vec![dictionary! { "Event" => "View", "OCGs" => vec![layer.into()], "Category" => vec!["View".into()] }.into()],
                    },
                },
            );
        },
    );

    let outcome = pdfa(&q, &input).unwrap();

    assert_valid(output(&outcome));
}

// --- Lo que se rechaza -------------------------------------------------------------------------

#[test]
fn encrypted_is_refused() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let plain = write(&tmp.path().join("claro.pdf"), &spec(1));
    let locked = encrypt(&q, &plain, "cifrado.pdf", "", "dueño", &["--print=none"]);

    let with_user = encrypt(&q, &plain, "con-clave.pdf", "abc", "dueño", &[]);

    for input in [locked, with_user] {
        let detail = refusal(pdfa(&q, &input));

        assert!(detail.contains("Desbloquéalo"), "{detail}");
    }
}

#[test]
fn signed_is_refused() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = write(
        &tmp.path().join("firmado.pdf"),
        &Spec {
            signed: true,
            ..spec(1)
        },
    );

    let detail = refusal(pdfa(&q, &input));

    assert!(detail.contains("firma"), "{detail}");
}

fn missing_font(path: &Path, base: &str) -> PathBuf {
    build(
        path,
        "BT /F1 12 Tf 20 150 Td (hola) Tj ET",
        dictionary! { "Font" => dictionary! { "F1" => dictionary! {
            "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => base,
            "Encoding" => "WinAnsiEncoding",
        } } },
        |_, _, _| {},
    )
}

/// Una fuente que no está en el equipo no se puede incrustar: se dice cuál.
#[test]
fn font_that_cannot_be_embedded_is_refused() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    for base in ["FuenteQueNoExiste-Negrita", "ZapfDingbats"] {
        let input = missing_font(&tmp.path().join(format!("{base}.pdf")), base);

        let detail = refusal(pdfa(&q, &input));

        assert!(detail.contains(base), "{detail}");
    }
}

/// Una casilla dibujada con ZapfDingbats (lo habitual): esa fuente no tiene sustituta.
#[test]
fn checkbox_with_zapf_dingbats_is_refused() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = build(
        &tmp.path().join("casilla.pdf"),
        "",
        Dictionary::new(),
        |d, page, catalog| {
            let zadb = d.add_object(dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "ZapfDingbats",
            });
            let resources = dictionary! { "Font" => dictionary! { "ZaDb" => zadb } };
            let on = d.add_object(Stream::new(
                dictionary! {
                    "Type" => "XObject", "Subtype" => "Form",
                    "BBox" => vec![0.into(), 0.into(), 20.into(), 20.into()],
                    "Resources" => resources.clone(),
                },
                b"BT /ZaDb 14 Tf 3 4 Td (4) Tj ET".to_vec(),
            ));
            let off = d.add_object(Stream::new(
                dictionary! {
                    "Type" => "XObject", "Subtype" => "Form",
                    "BBox" => vec![0.into(), 0.into(), 20.into(), 20.into()],
                },
                Vec::new(),
            ));
            let widget = d.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "FT" => "Btn",
                "T" => Object::string_literal("acepto"), "V" => "Yes", "AS" => "Yes", "F" => 4,
                "Rect" => vec![20.into(), 20.into(), 40.into(), 40.into()], "P" => page,
                "AP" => dictionary! { "N" => dictionary! { "Yes" => on, "Off" => off } },
            });
            page_mut(d, page).set("Annots", vec![widget.into()]);
            catalog.set(
                "AcroForm",
                dictionary! { "Fields" => vec![widget.into()], "DR" => resources },
            );
        },
    );

    let detail = refusal(pdfa(&q, &input));

    assert!(detail.contains("ZapfDingbats"), "{detail}");
}

/// Review Focus 5: color CMYK sin un perfil que lo describa.
#[test]
fn cmyk_is_refused() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let operator = build(
        &tmp.path().join("cmyk.pdf"),
        "0 0 0 1 k 20 20 50 50 re f",
        Dictionary::new(),
        |_, _, _| {},
    );
    let image = build(
        &tmp.path().join("cmyk-imagen.pdf"),
        "q 100 0 0 100 20 20 cm /Im0 Do Q",
        Dictionary::new(),
        |d, page, _| {
            let image = d.add_object(Stream::new(
                dictionary! {
                    "Type" => "XObject", "Subtype" => "Image", "Width" => 2, "Height" => 1,
                    "ColorSpace" => "DeviceCMYK", "BitsPerComponent" => 8,
                },
                vec![0, 0, 0, 255, 255, 0, 0, 0],
            ));
            page_mut(d, page).set(
                "Resources",
                dictionary! { "XObject" => dictionary! { "Im0" => image } },
            );
        },
    );

    for input in [operator, image] {
        let detail = refusal(pdfa(&q, &input));

        assert!(detail.contains("CMYK"), "{detail}");
    }
}

// --- Documentos reales -------------------------------------------------------------------------

/// Copias de los ejemplos locales (`sp_examples`) y del corpus: cada una sale como PDF/A-2b
/// válido o se rechaza con motivo; ninguna sale «PDF/A» sin serlo. Los ejemplos tienen que salir.
#[test]
fn real_documents_become_pdfa_or_are_refused() {
    let q = qpdf_or_skip!();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tmp = tempfile::tempdir().unwrap();
    let mut seen = 0;
    let examples: Vec<PathBuf> = sp_examples::all_present()
        .into_iter()
        .map(|(_, p)| p)
        .collect();
    let corpus_dir = root.join("target/corpus/ida-vuelta");
    let corpus: Vec<PathBuf> = match fs::read_dir(&corpus_dir) {
        Ok(entries) => {
            let mut files: Vec<PathBuf> = entries
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|e| e == "pdf"))
                .collect();
            files.sort();
            files
        }
        Err(_) => {
            eprintln!("SKIP: sin {}", corpus_dir.display());
            Vec::new()
        }
    };
    for (files, must) in [(examples, true), (corpus, false)] {
        for file in files {
            seen += 1;
            // Cada uno en su carpeta: la salida no debe chocar con otra copia.
            let work = tmp.path().join(seen.to_string());
            fs::create_dir(&work).unwrap();
            let copy = work.join(file.file_name().unwrap());
            fs::copy(&file, &copy).unwrap();
            match pdfa(&q, &copy) {
                Ok(outcome) => {
                    let out = output(&outcome);
                    assert_not_pdfa(&copy);
                    assert_valid(out);
                    let worst = worst_difference(&copy, out, 3);
                    eprintln!(
                        "OK {} (diferencia {worst}): {:?}",
                        name(&copy),
                        outcome.notices
                    );
                    assert!(worst < 24, "{}: se ve distinto ({worst})", name(&copy));
                    assert_eq!(text(out), text(&copy), "{}: el texto cambió", name(&copy));
                }
                Err(e) => {
                    assert!(!must, "{}: {e:?}", name(&copy));
                    assert_eq!(e.code, ErrorCode::Unsupported, "{}: {e:?}", name(&copy));
                    eprintln!("RECHAZO {}: {:?}", name(&copy), e.detail);
                }
            }
            fs::remove_dir_all(&work).unwrap();
        }
    }
    eprintln!("{seen} documentos");
}

// --- PDF/A de otros programas y adjuntos -------------------------------------------------------

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/pdfa")
        .join(name)
}

/// El perfil de salida de un PDF.
fn output_profile(path: &Path) -> Vec<u8> {
    let d = Document::load(path).unwrap();
    let intents = d.catalog().unwrap().get(b"OutputIntents").unwrap();
    let intents = d
        .dereference(intents)
        .unwrap()
        .1
        .as_array()
        .unwrap()
        .clone();
    let intent = d
        .dereference(&intents[0])
        .unwrap()
        .1
        .as_dict()
        .unwrap()
        .clone();
    let profile = intent
        .get(b"DestOutputProfile")
        .unwrap()
        .as_reference()
        .unwrap();
    let s = d.get_object(profile).unwrap().as_stream().unwrap();
    s.decompressed_content()
        .unwrap_or_else(|_| s.content.clone())
}

/// Un PDF/A-2b de LibreOffice sigue siendo válido, con su perfil de salida y sin avisos de nivel.
#[test]
fn external_pdfa_2b_keeps_its_profile() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("externo-2b.pdf");
    fs::copy(fixture("externo-2b.pdf"), &input).unwrap();

    let outcome = pdfa(&q, &input).unwrap();

    let out = output(&outcome);
    assert_valid(out);
    assert!(
        !outcome.notices.iter().any(|n| n.contains("decía cumplir")),
        "{:?}",
        outcome.notices
    );
    assert_eq!(output_profile(out), output_profile(&input));
    assert_eq!(text(out), text(&input));
}

/// Un PDF/A-2u sale como PDF/A-2b, avisando del nivel.
#[test]
fn external_pdfa_2u_warns_about_its_level() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("externo-2u.pdf");
    fs::copy(fixture("externo-2u.pdf"), &input).unwrap();

    let outcome = pdfa(&q, &input).unwrap();

    let out = output(&outcome);
    assert_valid(out);
    assert!(
        outcome.notices.iter().any(|n| n.contains("PDF/A-2u")),
        "{:?}",
        outcome.notices
    );
}

/// Un adjunto que es PDF/A-2b se conserva (con `/F` y `/UF`); uno que no lo es, no.
#[test]
fn pdfa_attachments_are_kept() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let inner = write(&tmp.path().join("interno.pdf"), &spec(1));
    let inner = pdfa(&q, &inner).unwrap();
    let inner = fs::read(output(&inner)).unwrap();
    let input = tmp.path().join("con-adjuntos.pdf");
    write(&input, &spec(1));
    let mut d = Document::load(&input).unwrap();
    let mut entries = Vec::new();
    for (name, bytes) in [
        ("bueno.pdf", inner.clone()),
        ("malo.txt", b"texto-que-no-es-pdfa".to_vec()),
    ] {
        let data = d.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile" }, bytes));
        let spec = d.add_object(dictionary! {
            "Type" => "Filespec", "F" => Object::string_literal(name),
            "EF" => dictionary! { "F" => data },
        });
        entries.push(Object::string_literal(name));
        entries.push(spec.into());
    }
    d.catalog_mut().unwrap().set(
        "Names",
        dictionary! { "EmbeddedFiles" => dictionary! { "Names" => entries } },
    );
    d.save(&input).unwrap();

    let outcome = pdfa(&q, &input).unwrap();

    let out = output(&outcome);
    assert_valid(out);
    let bytes = fs::read(out).unwrap();
    assert!(!contains(&bytes, b"texto-que-no-es-pdfa"));
    let d = Document::load(out).unwrap();
    let names = d.catalog().unwrap().get(b"Names").unwrap();
    let names = d.dereference(names).unwrap().1.as_dict().unwrap();
    let tree = d
        .dereference(names.get(b"EmbeddedFiles").unwrap())
        .unwrap()
        .1
        .as_dict()
        .unwrap();
    let list = tree.get(b"Names").unwrap().as_array().unwrap();
    assert_eq!(list.len(), 2, "solo el adjunto PDF/A");
    let spec = d.dereference(&list[1]).unwrap().1.as_dict().unwrap();
    assert!(spec.has(b"UF"));
    assert!(
        outcome.notices.iter().any(|n| n.contains("adjuntos")),
        "{:?}",
        outcome.notices
    );
}

/// Lo que imprime Edge/Chrome («Guardar como PDF», Skia) lleva tipos de objeto que ISO 32000-1 no
/// define (`/ParentTree`): ninguna regla de PDF/A-2b depende de ellos.
#[test]
fn edge_printed_pdf_becomes_pdfa() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("edge.pdf");
    fs::copy(fixture("edge.pdf"), &input).unwrap();
    assert_not_pdfa(&input);

    let outcome = pdfa(&q, &input).unwrap();

    let out = output(&outcome);
    assert_valid(out);
    assert_eq!(text(out), text(&input));
}

/// Un adjunto que dice ser PDF/A pero cuyas páginas heredan los recursos no se conserva.
#[test]
fn attachment_with_inherited_resources_is_dropped() {
    let q = qpdf_or_skip!();
    let tmp = tempfile::tempdir().unwrap();
    let inner = write(&tmp.path().join("interno.pdf"), &spec(1));
    let inner = pdfa(&q, &inner).unwrap();
    // Los recursos de la página pasan al árbol de páginas.
    let mut d = Document::load(output(&inner)).unwrap();
    let page = d.get_pages()[&1];
    let resources = d
        .get_dictionary_mut(page)
        .unwrap()
        .remove(b"Resources")
        .unwrap();
    let tree = d
        .get_dictionary(page)
        .unwrap()
        .get(b"Parent")
        .unwrap()
        .as_reference()
        .unwrap();
    d.get_dictionary_mut(tree)
        .unwrap()
        .set("Resources", resources);
    let mut inner = Vec::new();
    d.save_to(&mut inner).unwrap();
    let input = tmp.path().join("con-adjunto.pdf");
    write(&input, &spec(1));
    let mut d = Document::load(&input).unwrap();
    let data = d.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile" }, inner));
    let spec = d.add_object(dictionary! {
        "Type" => "Filespec", "F" => Object::string_literal("a.pdf"),
        "UF" => Object::string_literal("a.pdf"), "EF" => dictionary! { "F" => data },
    });
    d.catalog_mut().unwrap().set(
        "Names",
        dictionary! { "EmbeddedFiles" => dictionary! { "Names" => vec![Object::string_literal("a.pdf"), spec.into()] } },
    );
    d.save(&input).unwrap();

    let outcome = pdfa(&q, &input).unwrap();

    assert_valid(output(&outcome));
    assert!(
        outcome.notices.iter().any(|n| n.contains("adjuntos")),
        "{:?}",
        outcome.notices
    );
}
