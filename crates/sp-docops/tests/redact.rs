//! Redactar. Lo que se tacha no puede estar en **ningún objeto** de la copia: se descifra, se
//! descomprimen todos los flujos y se mira cada cadena, nombre y dato.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{ctx, encrypt, exec, exec_with, listing, name, output, pdfium, read, try_read};
use image::RgbaImage;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use sp_core::{CancelToken, ErrorCode, JobCtx, JobOutcome, SpResult};
use sp_docops::{Box2, DocOp, RedactArea};
use sp_organize::Qpdf;

fn area(page: u32, x: f32, y: f32, w: f32, h: f32) -> RedactArea {
    RedactArea {
        page,
        at: Box2 { x, y, w, h },
    }
}

fn redact(qpdf: &Qpdf, input: &Path, areas: &[RedactArea]) -> SpResult<JobOutcome> {
    let op = DocOp::Redact {
        areas: areas.to_vec(),
        keep_text: true,
    };
    exec(qpdf, &op, input, None)
}

// --- Buscar en todos los objetos ------------------------------------------------------------------

/// El documento sin cifrar y con los flujos descomprimidos, según qpdf, y sus bytes.
fn opened(qpdf: &Qpdf, path: &Path, password: Option<&str>) -> (Document, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("abierto.pdf");
    let mut args: Vec<String> = password
        .map(|p| format!("--password={p}"))
        .into_iter()
        .collect();
    args.extend(
        [
            path.to_str().unwrap(),
            "--decrypt",
            "--object-streams=disable",
            "--decode-level=specialized",
            "--stream-data=uncompress",
            plain.to_str().unwrap(),
        ]
        .map(str::to_owned),
    );
    qpdf.run(&args, &ctx()).unwrap();
    (Document::load(&plain).unwrap(), fs::read(&plain).unwrap())
}

fn gather(object: &Object, into: &mut Vec<Vec<u8>>) {
    match object {
        Object::String(bytes, _) | Object::Name(bytes) => into.push(bytes.clone()),
        Object::Array(items) => items.iter().for_each(|v| gather(v, into)),
        Object::Dictionary(dict) => gather_dict(dict, into),
        Object::Stream(stream) => {
            gather_dict(&stream.dict, into);
            into.push(
                stream
                    .decompressed_content()
                    .unwrap_or_else(|_| stream.content.clone()),
            );
        }
        _ => {}
    }
}

fn gather_dict(dict: &Dictionary, into: &mut Vec<Vec<u8>>) {
    for (key, value) in dict.iter() {
        into.push(key.clone());
        gather(value, into);
    }
}

/// Cuáles de `words` aparecen en alguna parte del archivo.
fn present<'a>(
    qpdf: &Qpdf,
    path: &Path,
    password: Option<&str>,
    words: &[&'a str],
) -> Vec<&'a str> {
    let (doc, bytes) = opened(qpdf, path, password);
    let mut all = vec![bytes, fs::read(path).unwrap()];
    gather_dict(&doc.trailer, &mut all);
    doc.objects.values().for_each(|o| gather(o, &mut all));
    words
        .iter()
        .filter(|word| {
            let plain = word.as_bytes().to_vec();
            let wide: Vec<u8> = word.encode_utf16().flat_map(u16::to_be_bytes).collect();
            let hex: String = plain.iter().map(|b| format!("{b:02X}")).collect();
            [plain, wide, hex.into_bytes()].iter().any(|needle| {
                all.iter()
                    .any(|data| data.windows(needle.len()).any(|w| w == needle.as_slice()))
            })
        })
        .copied()
        .collect()
}

// --- Documentos de prueba -----------------------------------------------------------------------

fn text(value: &str) -> Object {
    Object::string_literal(value)
}

fn stream(d: &mut Document, dict: Dictionary, data: &str) -> ObjectId {
    d.add_object(Stream::new(dict, data.as_bytes().to_vec()))
}

fn form(d: &mut Document, data: &str, resources: Dictionary) -> ObjectId {
    stream(
        d,
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
            "Resources" => resources,
        },
        data,
    )
}

/// Una imagen RGB sin comprimir cuyos bytes repiten `word`.
fn picture(d: &mut Document, word: &str, side: i64) -> ObjectId {
    let len = usize::try_from(side * side * 3).unwrap();
    let data: Vec<u8> = word.bytes().cycle().take(len).collect();
    let mut image = Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => side, "Height" => side,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        },
        data,
    );
    image.allows_compression = false;
    d.add_object(image)
}

fn helvetica(d: &mut Document) -> ObjectId {
    d.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    })
}

/// Guarda un documento con estas páginas (sin `Parent`, que se pone aquí) y estas entradas de
/// catálogo.
fn save(
    mut d: Document,
    path: &Path,
    tree: ObjectId,
    pages: &[ObjectId],
    catalog: Dictionary,
) -> PathBuf {
    for &page in pages {
        d.get_object_mut(page)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Parent", tree);
    }
    d.objects.insert(
        tree,
        dictionary! {
            "Type" => "Pages",
            "Count" => i64::try_from(pages.len()).unwrap(),
            "Kids" => pages.iter().map(|&p| p.into()).collect::<Vec<Object>>(),
        }
        .into(),
    );
    let mut root = dictionary! { "Type" => "Catalog", "Pages" => tree };
    root.extend(&catalog);
    let root = d.add_object(root);
    d.trailer.set("Root", root);
    d.save(path).unwrap();
    path.to_path_buf()
}

fn page(d: &mut Document, content: &str, resources: Object) -> ObjectId {
    let content = stream(d, Dictionary::new(), content);
    d.add_object(dictionary! {
        "Type" => "Page",
        "MediaBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
        "Resources" => resources,
        "Contents" => content,
    })
}

fn set(d: &mut Document, object: ObjectId, key: &str, value: impl Into<Object>) {
    d.get_object_mut(object)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set(key, value);
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Object {
    vec![x0.into(), y0.into(), x1.into(), y1.into()].into()
}

/// Todo lo que no puede quedar de la primera página.
const SECRETS: [&str; 22] = [
    "TEXTOSECRETO",
    "OTROSECRETO",
    "IMAGENSECRETA",
    "NOTASECRETA",
    "VALORSECRETO",
    "NOMBRESECRETO",
    "MARCADORSECRETO",
    "XMPSECRETO",
    "INFOSECRETO",
    "ADJUNTOSECRETO",
    "ALTSECRETO",
    "DESTINOSECRETO",
    "HILOSECRETO",
    "FORMSECRETO",
    "PATRONSECRETO",
    "CAPASECRETA",
    "PIEZASECRETA",
    "SCRIPTSECRETO",
    "MINIATURASECRETA",
    "PROPIEDADSECRETA",
    "ANIDADOSECRETO",
    "MASCARASECRETA",
];

/// Página 1: todas las formas en que lo tachado puede vivir en un PDF. Página 2: lo que debe
/// quedarse, y referencias hacia la primera. Las dos comparten el diccionario de recursos (pero no
/// los dibujos: la segunda tiene el suyo).
fn hostile(dir: &Path) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let font = helvetica(&mut d);
    let fonts = dictionary! { "F1" => font };
    let own = dictionary! { "Font" => fonts.clone() };

    let image = picture(&mut d, "IMAGENSECRETA", 20);
    let only = form(
        &mut d,
        "BT /F1 10 Tf 10 60 Td (FORMSECRETO) Tj ET",
        own.clone(),
    );
    // Un formulario compartido y entero en las dos, que en sus recursos lista otro que no usa.
    let inner = form(&mut d, "BT /F1 8 Tf (ANIDADOSECRETO) Tj ET", own.clone());
    let logo = form(
        &mut d,
        "0 0.5 0 rg 250 250 30 30 re f",
        dictionary! { "XObject" => dictionary! { "Inner" => inner } },
    );
    let pattern = stream(
        &mut d,
        dictionary! {
            "Type" => "Pattern", "PatternType" => 1, "PaintType" => 1, "TilingType" => 1,
            "BBox" => rect(0, 0, 50, 12), "XStep" => 50, "YStep" => 12,
            "Resources" => own.clone(),
        },
        "BT /F1 10 Tf 0 2 Td (PATRONSECRETO) Tj ET",
    );
    let mask = form(&mut d, "% MASCARASECRETA", Dictionary::new());
    let state = d.add_object(dictionary! {
        "Type" => "ExtGState", "SMask" => dictionary! { "S" => "Alpha", "G" => mask },
    });
    let layer = d.add_object(dictionary! { "Type" => "OCG", "Name" => text("CAPASECRETA") });
    let property = d.add_object(dictionary! { "MCID" => 0, "Alt" => text("PROPIEDADSECRETA") });
    let mark = form(&mut d, "0 0.5 0 rg 250 250 30 30 re f", Dictionary::new());
    let resources = d.add_object(dictionary! {
        "Font" => fonts,
        "XObject" => dictionary! { "Im" => image, "Only" => only, "Logo" => logo, "Mark" => mark },
        "Pattern" => dictionary! { "P1" => pattern },
        "ExtGState" => dictionary! { "G1" => state },
        "Properties" => dictionary! { "oc" => layer, "p0" => property },
    });

    let first = page(
        &mut d,
        "BT /F1 14 Tf 20 270 Td (TEXTOSECRETO) Tj 0 -20 Td [(OTRO) -10 (SECRETO)] TJ ET\n\
         q 60 0 0 60 20 150 cm /Im Do Q /Only Do /Logo Do\n\
         q /Pattern cs /P1 scn 150 150 100 24 re f Q\n\
         /OC /oc BDC BT /F1 10 Tf 20 120 Td (CAPASECRETA) Tj ET EMC\n\
         /Span /p0 BDC EMC q /G1 gs Q",
        resources.into(),
    );
    let second = page(
        &mut d,
        "BT /F1 14 Tf 20 250 Td (pagina2 visible) Tj ET /Mark Do",
        resources.into(),
    );

    // Campo, nota, respuesta en la otra página, enlace y destinos.
    let widget = d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "T" => text("NOMBRESECRETO"),
        "V" => text("VALORSECRETO"), "F" => 4, "Rect" => rect(20, 90, 200, 110), "P" => first,
        "DA" => text("/F1 12 Tf 0 g"),
    });
    let note = d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Text", "F" => 4, "Rect" => rect(220, 90, 240, 110),
        "Contents" => text("NOTASECRETA"), "P" => first,
    });
    set(&mut d, first, "Annots", vec![widget.into(), note.into()]);
    let reply = d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Text", "F" => 2, "Rect" => rect(10, 10, 30, 30),
        "Contents" => text("respuesta"), "IRT" => note, "P" => second,
    });
    let link = d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Link", "Rect" => rect(20, 40, 120, 60),
        "Dest" => vec![first.into(), "Fit".into()],
    });
    let named = d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Link", "Rect" => rect(130, 40, 200, 60),
        "A" => dictionary! { "S" => "GoTo", "D" => text("DESTINOSECRETO") },
    });
    let mail = d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Link", "Rect" => rect(210, 40, 280, 60),
        "A" => dictionary! { "S" => "URI", "URI" => text("https://example.invalid/TEXTOSECRETO") },
    });
    let launch = d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Link", "Rect" => rect(210, 10, 280, 30),
        "A" => dictionary! { "S" => "JavaScript", "JS" => text("SCRIPTSECRETO") },
    });
    set(
        &mut d,
        second,
        "Annots",
        vec![
            reply.into(),
            link.into(),
            named.into(),
            mail.into(),
            launch.into(),
        ],
    );

    // Lo que cuelga de las páginas: hilo de artículo, `PieceInfo`, miniatura y metadatos.
    let thread = d.new_object_id();
    let bead1 = d.new_object_id();
    let bead2 = d.add_object(dictionary! {
        "Type" => "Bead", "T" => thread, "P" => second, "R" => rect(0, 0, 10, 10),
        "N" => bead1, "V" => bead1,
    });
    d.objects.insert(
        bead1,
        dictionary! {
            "Type" => "Bead", "T" => thread, "P" => first, "R" => rect(0, 0, 10, 10),
            "N" => bead2, "V" => bead2,
        }
        .into(),
    );
    d.objects.insert(
        thread,
        dictionary! { "F" => bead1, "I" => dictionary! { "Title" => text("HILOSECRETO") } }.into(),
    );
    set(&mut d, second, "B", vec![bead2.into()]);
    let piece = dictionary! { "App" => dictionary! { "Private" => text("PIEZASECRETA") } };
    let thumb = picture(&mut d, "MINIATURASECRETA", 8);
    let xmp = stream(
        &mut d,
        dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        "<x:xmpmeta>XMPSECRETO</x:xmpmeta>",
    );
    for p in [first, second] {
        set(&mut d, p, "PieceInfo", piece.clone());
        set(&mut d, p, "Thumb", thumb);
        set(&mut d, p, "Metadata", xmp);
        set(&mut d, p, "StructParents", 0);
    }
    if let Ok(Object::Stream(s)) = d.get_object_mut(logo) {
        s.dict.set("Metadata", xmp);
        s.dict.set("PieceInfo", piece.clone());
    }

    // El catálogo.
    let outlines = d.new_object_id();
    let item = d.add_object(dictionary! {
        "Title" => text("MARCADORSECRETO"), "Parent" => outlines,
        "Dest" => vec![first.into(), "Fit".into()],
    });
    d.objects.insert(
        outlines,
        dictionary! { "Type" => "Outlines", "First" => item, "Last" => item, "Count" => 1 }.into(),
    );
    let file = stream(
        &mut d,
        dictionary! { "Type" => "EmbeddedFile" },
        "ADJUNTOSECRETO",
    );
    let filespec = d.add_object(dictionary! {
        "Type" => "Filespec", "F" => text("nota.txt"), "EF" => dictionary! { "F" => file },
    });
    let root = d.new_object_id();
    let element = d.add_object(dictionary! {
        "Type" => "StructElem", "S" => "Figure", "P" => root, "Pg" => first,
        "Alt" => text("ALTSECRETO"), "K" => 0,
    });
    d.objects.insert(
        root,
        dictionary! { "Type" => "StructTreeRoot", "K" => vec![element.into()] }.into(),
    );
    let acroform = d.add_object(dictionary! {
        "Fields" => vec![widget.into()], "DR" => own, "NeedAppearances" => true,
    });
    let info = d.add_object(dictionary! { "Title" => text("INFOSECRETO") });
    d.trailer.set("Info", info);
    let catalog = dictionary! {
        "Outlines" => outlines,
        "Metadata" => xmp,
        "AcroForm" => acroform,
        "StructTreeRoot" => root,
        "MarkInfo" => dictionary! { "Marked" => true },
        "Threads" => vec![thread.into()],
        "OpenAction" => dictionary! { "S" => "JavaScript", "JS" => text("SCRIPTSECRETO") },
        "OCProperties" => dictionary! {
            "OCGs" => vec![layer.into()],
            "D" => dictionary! { "OFF" => vec![layer.into()] },
        },
        "Names" => dictionary! {
            "EmbeddedFiles" => dictionary! {
                "Names" => vec![text("nota.txt"), filespec.into()],
            },
            "Dests" => dictionary! {
                "Names" => vec![
                    text("DESTINOSECRETO"),
                    vec![first.into(), "Fit".into()].into(),
                ],
            },
        },
    };
    save(d, &dir.join("hostil.pdf"), tree, &[first, second], catalog)
}

fn render(path: &Path, password: Option<&str>, index: usize, width: u32) -> RgbaImage {
    pdfium()
        .open(path, password)
        .unwrap()
        .render_page(index, width)
        .unwrap()
}

/// Píxeles de `[x0, x1) × [y0, y1)` en los que algún canal difiere en más de `tolerance`,
/// sin contar los de `except`.
fn differences(a: &RgbaImage, b: &RgbaImage, except: &[[u32; 4]], tolerance: u8) -> usize {
    assert_eq!(a.dimensions(), b.dimensions());
    a.enumerate_pixels()
        .filter(|&(x, y, p)| {
            !except
                .iter()
                .any(|&[x0, y0, x1, y1]| x >= x0 && x < x1 && y >= y0 && y < y1)
                && p.0
                    .iter()
                    .zip(b.get_pixel(x, y).0)
                    .any(|(&a, b)| a.abs_diff(b) > tolerance)
        })
        .count()
}

fn all_black(image: &RgbaImage, [x0, y0, x1, y1]: [u32; 4]) -> bool {
    (x0..x1).all(|x| (y0..y1).all(|y| image.get_pixel(x, y).0[0] < 30))
}

fn notice<'a>(outcome: &'a JobOutcome, part: &str) -> Option<&'a String> {
    outcome.notices.iter().find(|n| n.contains(part))
}

// --- Pruebas --------------------------------------------------------------------------------------

#[test]
fn nothing_of_the_redacted_page_is_in_any_object() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = hostile(dir.path());
    // La prueba no vale si la entrada no lo lleva.
    assert_eq!(present(&qpdf, &input, None, &SECRETS[..1]).len(), 1);
    let missing: Vec<&str> = SECRETS
        .iter()
        .filter(|s| **s != "OTROSECRETO" && present(&qpdf, &input, None, &[s]).is_empty())
        .copied()
        .collect();
    assert!(missing.is_empty(), "no están en la entrada: {missing:?}");

    // Solo una zona pequeña: el resto de la página también desaparece como texto.
    let done = redact(&qpdf, &input, &[area(1, 15.0, 10.0, 200.0, 45.0)]).unwrap();

    let out = output(&done);
    assert_eq!(name(out), "hostil-redactado.pdf");
    assert_eq!(present(&qpdf, out, None, &SECRETS), Vec::<&str>::new());
    let (doc, _) = opened(&qpdf, out, None);
    let catalog = doc.catalog().unwrap();
    let mut keys: Vec<&[u8]> = catalog.iter().map(|(k, _)| k.as_slice()).collect();
    keys.sort();
    assert_eq!(keys, [&b"Pages"[..], b"Type"]);
    assert!(doc.trailer.get(b"Info").is_err());
    let pages = doc.get_pages();
    assert_eq!(pages.len(), 2);
    // La tachada: solo la imagen.
    let first = doc.get_dictionary(pages[&1]).unwrap();
    let mut keys: Vec<&[u8]> = first.iter().map(|(k, _)| k.as_slice()).collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            &b"Contents"[..],
            b"MediaBox",
            b"Parent",
            b"Resources",
            b"Type"
        ]
    );

    let seen = read(out, None);
    assert_eq!(seen.text, ["", "pagina2 visible"]);
    // La segunda se ve igual.
    let (before, after) = (render(&input, None, 1, 600), render(out, None, 1, 600));
    assert_eq!(differences(&before, &after, &[], 8), 0);
    // Y la primera, salvo la zona, también; la zona, negra. Al ancho de la imagen (200 ppp sobre
    // 300 puntos), sin volver a muestrear.
    let (before, after) = (render(&input, None, 0, 833), render(out, None, 0, 833));
    assert!(all_black(&after, [43, 29, 596, 151]));
    let changed = differences(&before, &after, &[[40, 26, 600, 156]], 32);
    assert!(changed < 20, "{changed} píxeles distintos");

    // Los enlaces a la página tachada llevan a la nueva, no a la original.
    let links: Vec<_> = {
        let page = doc.get_dictionary(pages[&2]).unwrap();
        page.get(b"Annots")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|a| doc.get_dictionary(a.as_reference().unwrap()).unwrap())
            .collect()
    };
    assert_eq!(links.len(), 2);
    for link in links {
        assert_eq!(link.get(b"Subtype").unwrap().as_name().unwrap(), b"Link");
        let dest = link.get(b"Dest").unwrap().as_array().unwrap();
        assert_eq!(dest[0].as_reference().unwrap(), pages[&1]);
    }
    assert!(
        notice(&done, "La página 1 es ahora imagen").is_some(),
        "{:?}",
        done.notices
    );
    assert!(notice(&done, "marcadores, metadatos, adjuntos").is_some());
    assert!(notice(&done, "Se quitaron algunos enlaces").is_some());
    assert!(
        notice(&done, "También pasó a imagen").is_none(),
        "{:?}",
        done.notices
    );
}

#[test]
fn area_is_what_the_viewer_shows_in_every_rotation() {
    let qpdf = qpdf_or_skip!();
    for (rotate, unit) in [
        (0, 1),
        (90, 1),
        (180, 1),
        (270, 1),
        (0, 2),
        (90, 2),
        (-90, 1),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut d = Document::with_version("1.7");
        let tree = d.new_object_id();
        let font = helvetica(&mut d);
        // Bandas y marcas de colores que delatan cualquier desplazamiento.
        let first = page(
            &mut d,
            "1 0 0 rg 40 30 100 40 re f 0 0 1 rg 200 300 90 50 re f 0 1 0 rg 100 150 30 160 re f\n\
             0 g BT /F1 18 Tf 120 100 Td (GIROSECRETO) Tj ET",
            dictionary! { "Font" => dictionary! { "F1" => font } }.into(),
        );
        set(&mut d, first, "MediaBox", rect(0, 0, 400, 500));
        set(&mut d, first, "CropBox", rect(30, 20, 330, 420));
        set(&mut d, first, "Rotate", rotate);
        if unit != 1 {
            set(&mut d, first, "UserUnit", unit);
        }
        let input = save(
            d,
            &dir.path().join("giro.pdf"),
            tree,
            &[first],
            Dictionary::new(),
        );
        let size = pdfium().open(&input, None).unwrap().page_size_pt(0);
        let expected = if rotate % 180 == 0 {
            (300.0, 400.0)
        } else {
            (400.0, 300.0)
        };
        assert_eq!(size, expected, "giro {rotate}");

        // Las dos copias pintan la zona igual.
        let keep_text = rotate % 180 == 0;
        let done = redact_as(
            &qpdf,
            &input,
            &[area(1, 50.0, 60.0, 120.0, 80.0)],
            keep_text,
        );

        let out = output(&done);
        let after = pdfium().open(out, None).unwrap();
        let new = after.page_size_pt(0);
        assert!((new.0 - size.0).abs() < 0.1 && (new.1 - size.1).abs() < 0.1);
        let (doc, _) = opened(&qpdf, out, None);
        let dict = doc.get_dictionary(doc.get_pages()[&1]).unwrap();
        assert!(dict.get(b"Rotate").is_err() && dict.get(b"CropBox").is_err());
        assert_eq!(
            dict.get(b"UserUnit")
                .ok()
                .map(|u| u.as_float().unwrap() as i32),
            (unit != 1).then_some(unit)
        );
        let width = size.0 as u32 * 3;
        let (before, after) = (render(&input, None, 0, width), render(out, None, 0, width));
        let zone = [150, 180, 510, 420];
        assert!(all_black(&after, zone), "giro {rotate} unidad {unit}");
        // Fuera, lo mismo (los bordes de color pueden variar al volver a muestrear).
        let changed = differences(&before, &after, &[[146, 176, 514, 424]], 64);
        assert!(
            changed < (before.width() * before.height()) as usize / 100,
            "giro {rotate} unidad {unit}: {changed}"
        );
        assert_eq!(
            present(&qpdf, out, None, &["GIROSECRETO"]),
            Vec::<&str>::new()
        );
    }
}

/// Dos páginas, con lo que se le añada a cada una.
struct Two {
    d: Document,
    tree: ObjectId,
    font: ObjectId,
}

impl Two {
    fn new() -> Self {
        let mut d = Document::with_version("1.7");
        let tree = d.new_object_id();
        let font = helvetica(&mut d);
        Self { d, tree, font }
    }

    fn resources(&self) -> Dictionary {
        dictionary! { "Font" => dictionary! { "F1" => self.font } }
    }

    fn page(&mut self, content: &str, xobjects: &[(&str, ObjectId)]) -> ObjectId {
        let mut resources = self.resources();
        let mut found = Dictionary::new();
        for (name, id) in xobjects {
            found.set(*name, *id);
        }
        resources.set("XObject", found);
        page(&mut self.d, content, resources.into())
    }

    fn save(self, dir: &Path, pages: &[ObjectId], catalog: Dictionary) -> PathBuf {
        save(self.d, &dir.join("dos.pdf"), self.tree, pages, catalog)
    }
}

const SECRET_LINE: &str = "BT /F1 16 Tf 20 250 Td (CLAVESECRETA) Tj ET";
/// La zona que cubre [`SECRET_LINE`].
fn line_area() -> RedactArea {
    area(1, 10.0, 30.0, 200.0, 30.0)
}

#[test]
fn half_shown_shared_image_turns_the_other_page_into_an_image_too() {
    let qpdf = qpdf_or_skip!();
    // Una hoja escaneada repartida en dos páginas recortadas.
    for share_contents in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut two = Two::new();
        let image = picture(&mut two.d, "HOJAESCANEADA", 24);
        let content = "q 300 0 0 300 0 0 cm /Im Do Q";
        let left = two.page(content, &[("Im", image)]);
        let right = two.page(content, &[("Im", image)]);
        set(&mut two.d, left, "CropBox", rect(0, 0, 150, 300));
        set(&mut two.d, right, "CropBox", rect(150, 0, 300, 300));
        if share_contents {
            let shared = two
                .d
                .get_dictionary(left)
                .unwrap()
                .get(b"Contents")
                .unwrap()
                .clone();
            set(&mut two.d, right, "Contents", shared);
        }
        let input = two.save(dir.path(), &[left, right], Dictionary::new());

        let done = redact(&qpdf, &input, &[area(1, 10.0, 10.0, 50.0, 50.0)]).unwrap();

        let out = output(&done);
        assert_eq!(
            present(&qpdf, out, None, &["HOJAESCANEADA"]),
            Vec::<&str>::new()
        );
        assert!(
            notice(&done, "También pasó a imagen la página 2").is_some(),
            "{:?}",
            done.notices
        );
        let (before, after) = (render(&input, None, 1, 300), render(out, None, 1, 300));
        assert!(differences(&before, &after, &[], 96) < 300 * 600 / 50);
    }
}

#[test]
fn a_page_sharing_anything_drawn_becomes_an_image_even_if_shown_whole() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let image = picture(&mut two.d, "LOGOREPETIDO", 16);
    let content = "q 40 0 0 40 10 10 cm /Im Do Q BT /F1 12 Tf 20 250 Td (membrete) Tj ET";
    let first = two.page(content, &[("Im", image)]);
    let second = two.page(content, &[("Im", image)]);
    let third = two.page("BT /F1 12 Tf 20 250 Td (aparte) Tj ET", &[]);
    let input = two.save(dir.path(), &[first, second, third], Dictionary::new());

    let done = redact(&qpdf, &input, &[area(1, 5.0, 5.0, 100.0, 50.0)]).unwrap();

    let out = output(&done);
    assert_eq!(read(out, None).text, ["", "", "aparte"]);
    assert!(present(&qpdf, out, None, &["LOGOREPETIDO"]).is_empty());
    assert!(
        notice(&done, "También pasó a imagen la página 2").is_some(),
        "{:?}",
        done.notices
    );
}

#[test]
fn repeated_text_turns_the_page_into_an_image_and_is_announced() {
    let qpdf = qpdf_or_skip!();
    let contents = [
        SECRET_LINE,
        "BT /F1 16 Tf 20 900 Td (CLAVESECRETA) Tj ET",
        "% CLAVESECRETA\n0 0 m",
        "BT /F1 16 Tf 20 900 Td [(CLAVE) -5 (SECRETA)] TJ ET",
        "/Span <</ActualText (x) /Alt (CLAVESECRETA)>> BDC EMC",
        // Con otra codificación: los bytes no dicen nada, pero se puede leer.
        "BT /F2 16 Tf 20 900 Td <010203040506050107050809> Tj ET",
    ];
    for content in contents {
        let dir = tempfile::tempdir().unwrap();
        let mut two = Two::new();
        let first = two.page(SECRET_LINE, &[]);
        let second = two.page(content, &[]);
        let letters: Vec<Object> = std::iter::once(1.into())
            .chain(["C", "L", "A", "V", "E", "S", "R", "T", "A"].map(|l| Object::Name(l.into())))
            .collect();
        let coded = two.d.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            "Encoding" => dictionary! { "Type" => "Encoding", "Differences" => letters },
        });
        let resources = dictionary! { "Font" => dictionary! { "F1" => two.font, "F2" => coded } };
        set(&mut two.d, second, "Resources", resources);
        let input = two.save(dir.path(), &[first, second], Dictionary::new());

        let done = redact(&qpdf, &input, &[line_area()]).unwrap();

        let out = output(&done);
        assert_eq!(read(out, None).text, ["", ""], "{content}");
        assert!(
            present(&qpdf, out, None, &["CLAVESECRETA"]).is_empty(),
            "{content}"
        );
    }
}

#[test]
fn hidden_layer_on_another_page_turns_it_into_an_image() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let layer = two
        .d
        .add_object(dictionary! { "Type" => "OCG", "Name" => text("borrador") });
    let first = two.page(SECRET_LINE, &[]);
    let second = two.page(
        "/OC /oc BDC BT /F1 12 Tf 20 100 Td (OCULTOENCAPA) Tj ET EMC 0 0 40 40 re f",
        &[],
    );
    let mut resources = two.resources();
    resources.set("Properties", dictionary! { "oc" => layer });
    set(&mut two.d, second, "Resources", resources);
    let catalog = dictionary! { "OCProperties" => dictionary! {
        "OCGs" => vec![layer.into()], "D" => dictionary! { "OFF" => vec![layer.into()] },
    } };
    let input = two.save(dir.path(), &[first, second], catalog);

    let done = redact(&qpdf, &input, &[line_area()]).unwrap();

    let out = output(&done);
    assert_eq!(
        present(&qpdf, out, None, &["OCULTOENCAPA"]),
        Vec::<&str>::new()
    );
    assert!(notice(&done, "También pasó a imagen la página 2").is_some());
    let (before, after) = (render(&input, None, 1, 300), render(out, None, 1, 300));
    let changed = differences(&before, &after, &[], 64);
    assert!(changed < 200, "{changed}");
}

/// Un campo con un widget en cada página, una nota sin apariencia en la segunda y un campo propio
/// de la segunda.
fn shared_field(dir: &Path) -> PathBuf {
    let mut two = Two::new();
    let first = two.page("", &[]);
    let second = two.page("BT /F1 12 Tf 20 250 Td (segunda) Tj ET", &[]);
    let parent = two.d.new_object_id();
    let widgets: Vec<ObjectId> = [first, second]
        .iter()
        .map(|&p| {
            two.d.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "Parent" => parent, "P" => p, "F" => 4,
                "Rect" => rect(20, 100, 220, 130),
            })
        })
        .collect();
    two.d.objects.insert(
        parent,
        dictionary! {
            "FT" => "Tx", "T" => text("dni"), "V" => text("DNISECRETO"),
            "DA" => text("/F1 12 Tf 0 g"),
            "Kids" => widgets.iter().map(|&w| w.into()).collect::<Vec<Object>>(),
        }
        .into(),
    );
    for (p, w) in [first, second].into_iter().zip(&widgets) {
        set(&mut two.d, p, "Annots", vec![(*w).into()]);
    }
    let form = two.d.add_object(dictionary! {
        "Fields" => vec![parent.into()], "DR" => two.resources(), "NeedAppearances" => true,
    });
    two.save(dir, &[first, second], dictionary! { "AcroForm" => form })
}

#[test]
fn form_values_are_covered_as_seen_and_fields_disappear() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = shared_field(dir.path());
    // El valor solo vive en el formulario: se ve en la página porque lo dibuja el visor.
    let zone = [40, 340, 440, 400];
    assert!(!all_black(&render(&input, None, 0, 600), zone));

    let done = redact(&qpdf, &input, &[area(1, 18.0, 168.0, 210.0, 34.0)]).unwrap();
    assert!(present(&qpdf, output(&done), None, &["DNISECRETO"]).is_empty());

    let out = output(&done);
    assert!(all_black(&render(out, None, 0, 600), zone));
    let (doc, _) = opened(&qpdf, out, None);
    assert!(doc.catalog().unwrap().get(b"AcroForm").is_err());
    let second = doc.get_dictionary(doc.get_pages()[&2]).unwrap();
    assert!(second.get(b"Annots").is_err());
    assert!(
        notice(&done, "se ve o se lee en la página 2").is_some(),
        "{:?}",
        done.notices
    );
    // En la otra página sigue a la vista.
    let (before, after) = (render(&input, None, 1, 833), render(out, None, 1, 833));
    assert!(differences(&before, &after, &[], 96) < 200);
}

#[test]
fn the_safe_copy_reads_form_values_without_flattening() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = shared_field(dir.path());
    // El valor tachado en la página 1 sigue a la vista en la 2, en otro widget del mismo campo.
    let done = redact_as(&qpdf, &input, &[area(1, 18.0, 168.0, 210.0, 34.0)], false);
    let out = output(&done);
    assert!(present(&qpdf, out, None, &["DNISECRETO"]).is_empty());
    assert!(all_black(&render(out, None, 0, 600), [40, 340, 440, 400]));
    assert!(
        notice(&done, "se ve o se lee en la página 2").is_some(),
        "{:?}",
        done.notices
    );
}

#[test]
fn notes_of_other_pages_stay_visible_without_their_text() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let first = two.page(SECRET_LINE, &[]);
    let second = two.page("BT /F1 12 Tf 20 250 Td (segunda) Tj ET", &[]);
    let note = two.d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Text", "F" => 4, "Rect" => rect(100, 100, 120, 120),
        "Contents" => text("COMENTARIOPRIVADO"),
    });
    set(&mut two.d, second, "Annots", vec![note.into()]);
    let input = two.save(dir.path(), &[first, second], Dictionary::new());

    let done = redact(&qpdf, &input, &[line_area()]).unwrap();

    let out = output(&done);
    assert_eq!(
        present(&qpdf, out, None, &["COMENTARIOPRIVADO", "CLAVESECRETA"]),
        Vec::<&str>::new()
    );
    // La nota no trae apariencia: no se puede copiar como dibujo, así que la página pasa a imagen
    // con la nota a la vista.
    assert!(notice(&done, "También pasó a imagen la página 2").is_some());
    let (before, after) = (render(&input, None, 1, 300), render(out, None, 1, 300));
    assert!(differences(&before, &after, &[], 96) < 200);
}

#[test]
fn applying_the_redaction_removes_what_the_marks_of_the_pdf_cover() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let first = two.page(SECRET_LINE, &[]);
    let second = two.page("BT /F1 12 Tf 20 250 Td (segunda) Tj ET", &[]);
    let input = two.save(dir.path(), &[first, second], Dictionary::new());
    // Sin marcas no hay nada que aplicar.
    let apply = DocOp::ApplyRedactions {
        areas: vec![],
        keep_text: true,
    };
    let refused = exec(&qpdf, &apply, &input, None).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unsupported);
    assert!(
        format!("{refused:?}").contains("no tiene marcas de redacción"),
        "{refused:?}"
    );

    // Se marca (el texto sigue ahí) y se guarda para aplicarla otro día.
    let mark = DocOp::Annotate {
        add: vec![sp_docops::Annotation {
            page: 1,
            mark: sp_docops::Mark::Redact {
                rects: vec![line_area().at],
            },
        }],
        remove: vec![],
    };
    let marked = exec(&qpdf, &mark, &input, None).unwrap();
    let marked = output(&marked);
    assert_eq!(
        present(&qpdf, marked, None, &["CLAVESECRETA"]),
        ["CLAVESECRETA"]
    );

    let done = exec(&qpdf, &apply, marked, None).unwrap();

    let out = output(&done);
    assert_eq!(
        present(&qpdf, out, None, &["CLAVESECRETA"]),
        Vec::<&str>::new()
    );
    // La otra página conserva su texto y la zona se ve negra.
    assert!(read(out, None).text[1].contains("segunda"));
    assert!(notice(&done, "página 1").is_some(), "{:?}", done.notices);
}

#[test]
fn zones_given_now_are_applied_with_the_marks() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let first = two.page(SECRET_LINE, &[]);
    let input = two.save(dir.path(), &[first], Dictionary::new());
    let apply = DocOp::ApplyRedactions {
        areas: vec![line_area()],
        keep_text: false,
    };
    let done = exec(&qpdf, &apply, &input, None).unwrap();
    assert_eq!(name(output(&done)), "dos-redactado.pdf");
    assert_eq!(
        present(&qpdf, output(&done), None, &["CLAVESECRETA"]),
        Vec::<&str>::new()
    );
}

#[test]
fn a_hairline_zone_does_not_stop_the_redaction() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let first = two.page(SECRET_LINE, &[]);
    let input = two.save(dir.path(), &[first], Dictionary::new());
    // Un signo suelto en cuerpo pequeño da un recuadro de menos de un punto.
    let apply = DocOp::ApplyRedactions {
        areas: vec![line_area(), area(1, 150.0, 150.0, 0.4, 0.4)],
        keep_text: true,
    };
    let done = exec(&qpdf, &apply, &input, None).unwrap();
    assert_eq!(
        present(&qpdf, output(&done), None, &["CLAVESECRETA"]),
        Vec::<&str>::new()
    );
}

#[test]
fn keeps_the_encryption() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let plain = hostile(dir.path());
    let input = encrypt(&qpdf, &plain, "cifrado.pdf", "abre", "manda", &[]);
    let op = DocOp::Redact {
        areas: vec![area(1, 15.0, 10.0, 200.0, 45.0)],
        keep_text: true,
    };

    let refused = exec(&qpdf, &op, &input, None).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Password);
    let done = exec(&qpdf, &op, &input, Some("abre")).unwrap();

    let out = output(&done);
    assert!(try_read(out, None).is_none());
    assert!(try_read(out, Some("manda")).is_some());
    let seen = read(out, Some("abre"));
    assert!(seen.encrypted);
    assert_eq!(seen.text, ["", "pagina2 visible"]);
    assert_eq!(
        present(&qpdf, out, Some("abre"), &SECRETS),
        Vec::<&str>::new()
    );

    // La copia de solo imágenes, también.
    let images = DocOp::Redact {
        areas: vec![area(1, 15.0, 10.0, 200.0, 45.0)],
        keep_text: false,
    };
    let done = exec(&qpdf, &images, &input, Some("abre")).unwrap();
    let out = output(&done);
    assert!(try_read(out, None).is_none());
    assert_eq!(read(out, Some("abre")).text, ["", ""]);
    assert_eq!(
        present(&qpdf, out, Some("abre"), &SECRETS),
        Vec::<&str>::new()
    );

    // Con restricciones y sin contraseña de apertura.
    let open = encrypt(
        &qpdf,
        &plain,
        "restringido.pdf",
        "",
        "manda",
        &["--modify=none"],
    );
    let done = exec(&qpdf, &op, &open, None).unwrap();
    assert!(read(output(&done), None).encrypted);
}

#[test]
fn several_areas_on_several_pages() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = common::write(&dir.path().join("tres.pdf"), &common::spec(3));

    let areas = [
        area(1, 10.0, 30.0, 100.0, 30.0),
        area(3, 10.0, 30.0, 100.0, 30.0),
        area(3, 200.0, 200.0, 500.0, 500.0),
    ];
    let done = redact(&qpdf, &input, &areas).unwrap();

    assert_eq!(read(output(&done), None).text, ["", "pagina2", ""]);
    assert!(
        notice(&done, "Las páginas 1 y 3 son ahora imágenes").is_some(),
        "{:?}",
        done.notices
    );
    assert!(all_black(
        &render(output(&done), None, 2, 300),
        [210, 210, 300, 300]
    ));
    // `pagina1` se lee igual en ningún otro sitio: no hay aviso de repetidos.
    assert!(notice(&done, "se lee también").is_none());
}

#[test]
fn bad_areas_are_refused() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = common::write(&dir.path().join("una.pdf"), &common::spec(1));
    let bad = [
        vec![],
        vec![area(1, f32::NAN, 0.0, 10.0, 10.0)],
        vec![area(1, 0.0, 0.0, 0.5, 10.0)],
        vec![area(1, 0.0, 0.0, -10.0, 10.0)],
        vec![area(1, 0.0, 0.0, 1.0e9, 10.0)],
        vec![area(0, 0.0, 0.0, 10.0, 10.0)],
        vec![area(2, 0.0, 0.0, 10.0, 10.0)],
        vec![area(1, 300.0, 0.0, 10.0, 10.0)],
        vec![area(1, -20.0, 0.0, 10.0, 10.0)],
        vec![area(1, 0.0, 0.0, 10.0, 10.0); 501],
    ];
    for areas in bad {
        let error = redact(&qpdf, &input, &areas).unwrap_err();
        assert_eq!(error.code, ErrorCode::Unsupported, "{areas:?}");
    }
}

#[test]
fn huge_pages_are_refused() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let first = two.page("0 0 10 10 re f", &[]);
    set(&mut two.d, first, "MediaBox", rect(0, 0, 14_000, 14_000));
    let input = two.save(dir.path(), &[first], Dictionary::new());

    let error = redact(&qpdf, &input, &[area(1, 0.0, 0.0, 10.0, 10.0)]).unwrap_err();

    assert_eq!(error.code, ErrorCode::TooLarge);
    assert!(error.detail.unwrap().contains("página 1"));
}

#[test]
fn cancel_leaves_nothing() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = hostile(dir.path());
    for keep_text in [false, true] {
        let cancel = CancelToken::new();
        cancel.cancel();
        let op = DocOp::Redact {
            areas: vec![line_area()],
            keep_text,
        };

        let error = exec_with(&qpdf, &op, &input, None, &JobCtx::for_test(cancel)).unwrap_err();

        assert_eq!(error.code, ErrorCode::Cancelled);
        assert_eq!(listing(dir.path()), ["hostil.pdf"]);
    }
}

#[test]
fn debug_only_says_how_many() {
    let op = DocOp::Redact {
        areas: vec![line_area()],
        keep_text: false,
    };
    assert_eq!(format!("{op:?}"), "Redact { areas: 1, keep_text: false }");
}

#[test]
fn dynamic_xfa_is_refused() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let first = two.page("", &[]);
    let data = stream(&mut two.d, Dictionary::new(), "<xdp/>");
    let form = two
        .d
        .add_object(dictionary! { "Fields" => Vec::<Object>::new(), "XFA" => data });
    let input = two.save(dir.path(), &[first], dictionary! { "AcroForm" => form });

    let error = redact(&qpdf, &input, &[line_area()]).unwrap_err();

    assert_eq!(error.code, ErrorCode::Unsupported);
    assert!(error.detail.unwrap().contains("tachar"));
}

#[test]
fn dynamic_xfa_becomes_an_image_in_the_safe_copy() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let first = two.page("BT /F1 12 Tf 20 250 Td (Texto visible) Tj ET", &[]);
    let data = stream(&mut two.d, Dictionary::new(), "<xdp/>");
    let form = two
        .d
        .add_object(dictionary! { "Fields" => Vec::<Object>::new(), "XFA" => data });
    let input = two.save(dir.path(), &[first], dictionary! { "AcroForm" => form });

    // La copia segura es solo la imagen de lo que se ve: el formulario no llega a ella.
    let outcome = redact_as(&qpdf, &input, &[line_area()], false);
    let out = output(&outcome);
    assert_eq!(read(out, None).text, [""]);
    assert!(notice(&outcome, "XFA").is_some(), "{:?}", outcome.notices);
    assert!(present(&qpdf, out, None, &["xdp"]).is_empty());
}

/// Varias formas de esconder en otra página parte de una imagen compartida.
#[test]
fn shared_image_hidden_by_placement_turns_the_page_into_an_image() {
    let qpdf = qpdf_or_skip!();
    let shown = "q 40 0 0 40 10 10 cm /Im Do Q";
    let hidden = [
        // Fuera de la página, recortada (con y sin rectángulo) y sin tamaño.
        "q 40 0 0 40 500 10 cm /Im Do Q",
        "q 0 0 20 20 re W n 40 0 0 40 10 10 cm /Im Do Q",
        "q 0 0 m 300 0 l 0 300 l h W n 40 0 0 40 10 10 cm /Im Do Q",
        "q 0 0 0 0 10 10 cm /Im Do Q",
    ];
    for content in hidden {
        let dir = tempfile::tempdir().unwrap();
        let mut two = Two::new();
        let image = picture(&mut two.d, "IMAGENCOMPARTIDA", 16);
        let first = two.page(shown, &[("Im", image)]);
        let second = two.page(content, &[("Im", image)]);
        let input = two.save(dir.path(), &[first, second], Dictionary::new());

        let done = redact(&qpdf, &input, &[area(1, 5.0, 240.0, 60.0, 60.0)]).unwrap();

        assert_eq!(
            present(&qpdf, output(&done), None, &["IMAGENCOMPARTIDA"]),
            Vec::<&str>::new(),
            "{content}"
        );
        assert!(
            notice(&done, "También pasó a imagen la página 2").is_some(),
            "{content}"
        );
    }
}

/// Un PDF guardado «por encima»: la versión anterior de la página sigue en el archivo.
#[test]
fn earlier_revisions_are_not_carried_over() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let first = two.page(SECRET_LINE, &[]);
    let second = two.page("BT /F1 12 Tf 20 250 Td (VERSIONANTERIOR) Tj ET", &[]);
    let old = two
        .d
        .get_dictionary(second)
        .unwrap()
        .get(b"Contents")
        .unwrap();
    let old = old.as_reference().unwrap();
    let input = two.save(dir.path(), &[first, second], Dictionary::new());
    let mut bytes = fs::read(&input).unwrap();
    let saved = Document::load(&input).unwrap();
    let previous = String::from_utf8_lossy(&bytes)
        .rsplit("startxref")
        .next()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    let offset = bytes.len() + 1;
    let new = "BT /F1 12 Tf 20 250 Td (actual) Tj ET";
    let root = saved.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let mut update = format!(
        "\n{} 0 obj\n<< /Length {} >>\nstream\n{new}\nendstream\nendobj\n",
        old.0,
        new.len()
    );
    let table = bytes.len() + update.len();
    update.push_str(&format!(
        "xref\n{} 1\n{offset:010} 00000 n \ntrailer\n<< /Size {} /Root {} 0 R /Prev {previous} >>\nstartxref\n{table}\n%%EOF\n",
        old.0,
        saved.max_id + 1,
        root.0
    ));
    bytes.extend_from_slice(update.as_bytes());
    fs::write(&input, &bytes).unwrap();
    assert_eq!(common::read(&input, None).text[1], "actual");
    assert_eq!(present(&qpdf, &input, None, &["VERSIONANTERIOR"]).len(), 1);

    let done = redact(&qpdf, &input, &[line_area()]).unwrap();

    assert_eq!(
        present(
            &qpdf,
            output(&done),
            None,
            &["VERSIONANTERIOR", "CLAVESECRETA"]
        ),
        Vec::<&str>::new()
    );
}

/// Una máscara compartida con una página tachada se trata como la imagen.
#[test]
fn shared_mask_and_forms_are_followed() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let mask = two.d.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 16, "Height" => 16,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        },
        b"MASCARACOMPARTIDA"
            .iter()
            .copied()
            .cycle()
            .take(256)
            .collect(),
    ));
    let first_image = picture(&mut two.d, "fondo-uno", 16);
    let second_image = picture(&mut two.d, "fondo-dos", 16);
    for image in [first_image, second_image] {
        if let Ok(Object::Stream(s)) = two.d.get_object_mut(image) {
            s.dict.set("SMask", mask);
        }
    }
    // La segunda la tiene fuera de la página, y dentro de un formulario.
    let wrapper = form(
        &mut two.d,
        "q 40 0 0 40 500 10 cm /Im Do Q",
        dictionary! { "XObject" => dictionary! { "Im" => second_image } },
    );
    let first = two.page("q 40 0 0 40 10 10 cm /Im Do Q", &[("Im", first_image)]);
    let second = two.page("/Fm Do", &[("Fm", wrapper)]);
    let input = two.save(dir.path(), &[first, second], Dictionary::new());

    let done = redact(&qpdf, &input, &[area(1, 5.0, 240.0, 60.0, 60.0)]).unwrap();

    assert_eq!(
        present(&qpdf, output(&done), None, &["MASCARACOMPARTIDA"]),
        Vec::<&str>::new()
    );
    assert!(notice(&done, "También pasó a imagen la página 2").is_some());
}

// --- Lo que encontró la revisión -------------------------------------------------------------------

/// Redacta pidiendo una de las dos copias.
fn redact_as(qpdf: &Qpdf, input: &Path, areas: &[RedactArea], keep_text: bool) -> JobOutcome {
    let areas: Vec<serde_json::Value> = areas
        .iter()
        .map(|a| {
            let at = a.at;
            serde_json::json!({"page": a.page, "at": {"x": at.x, "y": at.y, "w": at.w, "h": at.h}})
        })
        .collect();
    let op: DocOp = serde_json::from_value(
        serde_json::json!({"op": "redact", "areas": areas, "keep_text": keep_text}),
    )
    .unwrap();
    exec(qpdf, &op, input, None).unwrap()
}

/// Como [`present`], sin distinguir mayúsculas y deshaciendo los `%XX` de las direcciones.
fn present_loosely(qpdf: &Qpdf, path: &Path, word: &str) -> bool {
    let (doc, bytes) = opened(qpdf, path, None);
    let mut all = vec![bytes];
    gather_dict(&doc.trailer, &mut all);
    doc.objects.values().for_each(|o| gather(o, &mut all));
    let needle = word.to_lowercase().into_bytes();
    all.iter().any(|data| {
        let mut decoded = Vec::new();
        let mut i = 0;
        while i < data.len() {
            let code = (data[i] == b'%')
                .then(|| data.get(i + 1..i + 3))
                .flatten()
                .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
            decoded.push(code.unwrap_or(data[i]).to_ascii_lowercase());
            i += if code.is_some() { 3 } else { 1 };
        }
        // Sin los ceros de UTF-16.
        decoded.retain(|&b| b != 0);
        decoded
            .windows(needle.len())
            .any(|w| w == needle.as_slice())
    })
}

const NAME_LINE: &str = "BT /F1 14 Tf 20 250 Td (Juan Perezgil) Tj ET";

fn name_area() -> RedactArea {
    area(1, 15.0, 34.0, 250.0, 22.0)
}

fn visible_page_two(extra: &str) -> String {
    format!("BT /F1 14 Tf 20 280 Td (pagina dos) Tj ET\n{extra}")
}

/// La primera página dice `first`; cada una de las siguientes, `pagina dos` y lo suyo.
fn named(dir: &Path, first: &str, others: &[&str]) -> PathBuf {
    let mut two = Two::new();
    let mut pages = vec![two.page(first, &[])];
    for content in others {
        pages.push(two.page(&visible_page_two(content), &[]));
    }
    two.save(dir, &pages, Dictionary::new())
}

#[test]
fn c1_a_secret_covered_with_its_label_is_still_noticed_elsewhere() {
    let qpdf = qpdf_or_skip!();
    let cases = [
        (
            "BT /F1 14 Tf 20 250 Td (Nombre: Juan Perezgil) Tj ET",
            "BT /F1 14 Tf 20 100 Td (Sr. Juan PEREZGIL) Tj ET",
        ),
        (
            "BT /F1 14 Tf 20 250 Td (Cuenta 9988776655 activa) Tj ET",
            "BT /F1 14 Tf 20 100 Td (Ref 9988776655) Tj ET",
        ),
    ];
    for (first, second) in cases {
        for keep_text in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let input = named(dir.path(), first, &[second]);

            let done = redact_as(&qpdf, &input, &[name_area()], keep_text);

            assert!(
                notice(&done, "se ve o se lee en la página 2").is_some(),
                "{keep_text}: {:?}",
                done.notices
            );
            assert_eq!(read(output(&done), None).text, ["", ""], "{keep_text}");
        }
    }
}

#[test]
fn c2_text_that_cannot_be_seen_does_not_survive() {
    let qpdf = qpdf_or_skip!();
    let hidden = [
        "BT /F1 14 Tf 3 Tr 20 100 Td (Perezgil) Tj ET",
        "1 g BT /F1 14 Tf 20 100 Td (Perezgil) Tj ET",
        "BT /F1 14 Tf 20 100 Td (Perezgil) Tj ET 0 g 0 80 300 50 re f",
        "q 0 0 5 5 re W n BT /F1 14 Tf 20 100 Td (Perezgil) Tj ET Q",
        "BT /F1 14 Tf 3 Tr 20 100 Td (Juan Perezgil) Tj ET",
    ];
    for content in hidden {
        for keep_text in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let input = named(dir.path(), NAME_LINE, &[content]);

            let done = redact_as(&qpdf, &input, &[name_area()], keep_text);

            assert!(
                !present_loosely(&qpdf, output(&done), "Perezgil"),
                "{keep_text}: {content}"
            );
            assert!(
                notice(&done, "se ve o se lee en la página 2").is_some(),
                "{keep_text}: {content}: {:?}",
                done.notices
            );
        }
    }
}

#[test]
fn i1_case_accents_and_encoded_links_do_not_survive() {
    let qpdf = qpdf_or_skip!();
    let contents = [
        "BT /F1 14 Tf 20 900 Td (PEREZGIL) Tj ET",
        "/Span << /ActualText (juan perezgil) >> BDC EMC",
        "/Span << /Alt <FEFF0050006500720065007A00670069006C> >> BDC EMC",
        "/Span << /Alt (P\\351rezgil) >> BDC EMC",
        "% PEREZGIL\n",
    ];
    for content in contents {
        let dir = tempfile::tempdir().unwrap();
        let input = named(dir.path(), NAME_LINE, &[content]);

        let done = redact_as(&qpdf, &input, &[name_area()], true);

        let out = output(&done);
        assert!(!present_loosely(&qpdf, out, "rezgil"), "{content}");
        assert!(present(&qpdf, out, None, &["006500720065007A"]).is_empty());
    }
    let links = [
        "https://ex.com/u/perezgil",
        "mailto:juan.perezgil@ex.com",
        "https://ex.com/?n=Juan%20Perezgil",
        "https://ex.com/?n=%50erezgil",
        "https://ex.com/P%C3%A9rezgil",
    ];
    for link in links {
        let dir = tempfile::tempdir().unwrap();
        let mut two = Two::new();
        let first = two.page(NAME_LINE, &[]);
        let second = two.page(&visible_page_two(""), &[]);
        let annotation = two.d.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Link", "Rect" => rect(20, 20, 200, 40),
            "A" => dictionary! { "S" => "URI", "URI" => text(link) },
        });
        set(&mut two.d, second, "Annots", vec![annotation.into()]);
        let input = two.save(dir.path(), &[first, second], Dictionary::new());

        let done = redact_as(&qpdf, &input, &[name_area()], true);

        assert!(!present_loosely(&qpdf, output(&done), "rezgil"), "{link}");
    }
    // Un nombre de recurso.
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let empty = form(&mut two.d, "", Dictionary::new());
    let first = two.page(NAME_LINE, &[]);
    let second = two.page(&visible_page_two("/Perezgil Do"), &[("Perezgil", empty)]);
    let input = two.save(dir.path(), &[first, second], Dictionary::new());

    let done = redact_as(&qpdf, &input, &[name_area()], true);

    assert!(!present_loosely(&qpdf, output(&done), "Perezgil"));
}

#[test]
fn i2_a_longer_word_in_view_does_not_excuse_a_hidden_copy() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = named(
        dir.path(),
        NAME_LINE,
        &[
            "BT /F1 14 Tf 20 200 Td (Perezgilberto) Tj ET",
            "/Span << /Alt (Perezgil) >> BDC EMC",
        ],
    );

    let done = redact_as(&qpdf, &input, &[name_area()], true);

    assert!(!present_loosely(&qpdf, output(&done), "Perezgil"));
}

#[test]
fn i3_type3_glyphs_and_jbig2_globals_of_redacted_pages_do_not_survive() {
    let qpdf = qpdf_or_skip!();
    // Una fuente Type 3 cuyos glifos son imágenes, usada en las dos páginas.
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let glyph = stream(
        &mut two.d,
        Dictionary::new(),
        &format!(
            "500 0 d0 q 500 0 0 700 0 0 cm BI /W 8 /H 8 /CS /G /BPC 8 ID {} EI Q",
            "SECRGLYF".repeat(8)
        ),
    );
    let other = stream(&mut two.d, Dictionary::new(), "500 0 d0 0 0 400 600 re f");
    let matrix: Vec<Object> = vec![
        0.001.into(),
        0.into(),
        0.into(),
        0.001.into(),
        0.into(),
        0.into(),
    ];
    let type3 = two.d.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type3", "FontBBox" => rect(0, 0, 500, 700),
        "FontMatrix" => matrix,
        "CharProcs" => dictionary! { "ga" => glyph, "gb" => other },
        "Encoding" => dictionary! {
            "Differences" => vec![97.into(), Object::Name(b"ga".to_vec()), Object::Name(b"gb".to_vec())],
        },
        "FirstChar" => 97, "LastChar" => 98, "Widths" => vec![500.into(), 500.into()],
        "Resources" => Dictionary::new(),
    });
    let first = two.page("BT /T3 40 Tf 20 250 Td (aaaa) Tj ET", &[]);
    let second = two.page("BT /T3 40 Tf 20 250 Td (b) Tj ET", &[]);
    for p in [first, second] {
        let fonts = dictionary! { "T3" => type3 };
        set(&mut two.d, p, "Resources", dictionary! { "Font" => fonts });
    }
    let input = two.save(dir.path(), &[first, second], Dictionary::new());
    for keep_text in [false, true] {
        let done = redact_as(
            &qpdf,
            &input,
            &[area(1, 10.0, 20.0, 200.0, 60.0)],
            keep_text,
        );
        assert_eq!(
            present(&qpdf, output(&done), None, &["SECRGLYF"]),
            Vec::<&str>::new(),
            "{keep_text}"
        );
    }

    // Dos imágenes JBIG2 distintas con el mismo diccionario de símbolos (o una copia de él).
    for same_object in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut two = Two::new();
        let symbols = "SECRGLOBAL".repeat(12);
        let globals: Vec<ObjectId> = (0..2)
            .map(|_| stream(&mut two.d, Dictionary::new(), &symbols))
            .collect();
        let second_globals = globals[usize::from(!same_object)];
        let pages: Vec<ObjectId> = [("uno", globals[0]), ("dos", second_globals)]
            .into_iter()
            .map(|(data, globals)| {
                let image = two.d.add_object(Stream::new(
                    dictionary! {
                        "Type" => "XObject", "Subtype" => "Image", "Width" => 8, "Height" => 8,
                        "ColorSpace" => "DeviceGray", "BitsPerComponent" => 1,
                        "Filter" => "JBIG2Decode",
                        "DecodeParms" => dictionary! { "JBIG2Globals" => globals },
                    },
                    data.as_bytes().to_vec(),
                ));
                two.page("q 40 0 0 40 10 10 cm /Im Do Q", &[("Im", image)])
            })
            .collect();
        let input = two.save(dir.path(), &pages, Dictionary::new());

        let done = redact_as(&qpdf, &input, &[area(1, 5.0, 240.0, 60.0, 60.0)], true);

        assert_eq!(
            present(&qpdf, output(&done), None, &["SECRGLOBAL"]),
            Vec::<&str>::new(),
            "same object {same_object}"
        );
    }
}

#[test]
fn i4_shared_images_do_not_survive_however_they_are_shown() {
    let qpdf = qpdf_or_skip!();
    let kept = [
        "q 200 0 0 200 50 0 cm /Im Do Q",
        "q 4.5 0 0 4.5 5 5 cm /Im Do Q",
        "q 200 0 0 200 50 0 cm /Im Do Q 1 g 0 0 300 220 re f",
        "q /G0 gs 200 0 0 200 50 0 cm /Im Do Q",
    ];
    for content in kept {
        let dir = tempfile::tempdir().unwrap();
        let mut two = Two::new();
        let image = picture(&mut two.d, "SECRETIMG", 40);
        let alpha = two
            .d
            .add_object(dictionary! { "Type" => "ExtGState", "ca" => 0 });
        let first = two.page("q 200 0 0 200 50 50 cm /Im Do Q", &[("Im", image)]);
        let second = two.page(content, &[("Im", image)]);
        set(
            &mut two.d,
            second,
            "Resources",
            dictionary! {
                "XObject" => dictionary! { "Im" => image },
                "ExtGState" => dictionary! { "G0" => alpha },
            },
        );
        let input = two.save(dir.path(), &[first, second], Dictionary::new());

        let done = redact_as(&qpdf, &input, &[area(1, 50.0, 50.0, 200.0, 200.0)], true);

        assert_eq!(
            present(&qpdf, output(&done), None, &["SECRETIMG"]),
            Vec::<&str>::new(),
            "{content}"
        );
    }
}

/// La copia por defecto: solo imágenes.
#[test]
fn by_default_every_page_is_only_an_image() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = hostile(dir.path());

    let done = redact_as(&qpdf, &input, &[area(1, 15.0, 10.0, 200.0, 45.0)], false);

    let out = output(&done);
    assert_eq!(present(&qpdf, out, None, &SECRETS), Vec::<&str>::new());
    let (doc, _) = opened(&qpdf, out, None);
    assert_eq!(read(out, None).text, ["", ""]);
    for id in doc.get_pages().into_values() {
        let page = doc.get_dictionary(id).unwrap();
        let mut keys: Vec<&[u8]> = page.iter().map(|(k, _)| k.as_slice()).collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                &b"Contents"[..],
                b"MediaBox",
                b"Parent",
                b"Resources",
                b"Type"
            ]
        );
    }
    for object in doc.objects.values() {
        let dict = match object {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &s.dict,
            _ => continue,
        };
        let kind = dict.get(b"Type").ok().and_then(|t| t.as_name().ok());
        assert!(!matches!(kind, Some(b"Font" | b"Annot")), "{dict:?}");
        let subtype = dict.get(b"Subtype").ok().and_then(|t| t.as_name().ok());
        assert!(!matches!(subtype, Some(b"Form" | b"Link")), "{dict:?}");
    }
    let (before, after) = (render(&input, None, 1, 833), render(out, None, 1, 833));
    assert!(differences(&before, &after, &[], 32) < 200);
    assert!(notice(&done, "Todas las páginas de la copia son ahora imágenes").is_some());
}

#[test]
fn pages_that_cannot_be_an_image_are_refused_with_a_clear_reason() {
    let qpdf = qpdf_or_skip!();
    for (width, height) in [(3, 14_400), (14_400, 3), (2, 300)] {
        for keep_text in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut two = Two::new();
            let first = two.page("0 0 1 1 re f", &[]);
            set(&mut two.d, first, "MediaBox", rect(0, 0, width, height));
            let input = two.save(dir.path(), &[first], Dictionary::new());
            let op = DocOp::Redact {
                areas: vec![area(1, 0.0, 0.0, 2.0, 2.0)],
                keep_text,
            };

            let error = exec(&qpdf, &op, &input, None).unwrap_err();

            assert_eq!(error.code, ErrorCode::Unsupported, "{width}x{height}");
            let detail = error.detail.unwrap();
            assert!(detail.contains("La página 1"), "{detail}");
        }
    }
}

#[test]
fn says_when_short_words_or_pictures_could_not_be_searched() {
    let qpdf = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let input = named(
        dir.path(),
        "BT /F1 14 Tf 20 250 Td (Ana Perezgil) Tj ET",
        &[""],
    );
    let done = redact_as(&qpdf, &input, &[name_area()], false);
    assert!(
        notice(&done, "menos de 4 caracteres").is_some(),
        "{:?}",
        done.notices
    );
    assert!(
        notice(&done, "se ve o se lee").is_none(),
        "{:?}",
        done.notices
    );

    let done = redact_as(&qpdf, &input, &[area(2, 0.0, 280.0, 10.0, 10.0)], false);
    assert!(
        notice(&done, "no había texto").is_some(),
        "{:?}",
        done.notices
    );
}

/// Diferencias que la comparación de dibujos no ve.
#[test]
fn faint_notes_and_layer_rules_are_not_changed_in_kept_pages() {
    let qpdf = qpdf_or_skip!();
    // Un cuadrado casi blanco sin apariencia.
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let first = two.page(SECRET_LINE, &[]);
    let second = two.page(&visible_page_two(""), &[]);
    let pale: Vec<Object> = vec![1.into(), 1.into(), 0.9.into()];
    let note = two.d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Square", "Rect" => rect(20, 20, 200, 120),
        "IC" => pale.clone(), "C" => pale,
    });
    set(&mut two.d, second, "Annots", vec![note.into()]);
    let input = two.save(dir.path(), &[first, second], Dictionary::new());
    let done = redact(&qpdf, &input, &[line_area()]).unwrap();
    let (before, after) = (
        render(&input, None, 1, 833),
        render(output(&done), None, 1, 833),
    );
    assert!(differences(&before, &after, &[], 12) < 200);

    // Texto que una regla de capas esconde, en gris muy claro.
    let dir = tempfile::tempdir().unwrap();
    let mut two = Two::new();
    let layer = two
        .d
        .add_object(dictionary! { "Type" => "OCG", "Name" => text("capa") });
    let rule = two.d.add_object(dictionary! {
        "Type" => "OCMD", "OCGs" => vec![layer.into()], "P" => "AllOff",
    });
    let first = two.page(SECRET_LINE, &[]);
    let second = two.page(
        "/OC /m BDC 0.9 g BT /F1 20 Tf 20 100 Td (BORRADOR) Tj ET EMC",
        &[],
    );
    let mut resources = two.resources();
    resources.set("Properties", dictionary! { "m" => rule });
    set(&mut two.d, second, "Resources", resources);
    let catalog = dictionary! { "OCProperties" => dictionary! {
        "OCGs" => vec![layer.into()], "D" => Dictionary::new(),
    } };
    let input = two.save(dir.path(), &[first, second], catalog);
    let done = redact(&qpdf, &input, &[line_area()]).unwrap();
    let (before, after) = (
        render(&input, None, 1, 833),
        render(output(&done), None, 1, 833),
    );
    assert!(differences(&before, &after, &[], 12) < 200);
    assert!(present(&qpdf, output(&done), None, &["BORRADOR"]).is_empty());
}

/// Secretos hechos de trozos cortos: se buscan enteros, con y sin espacios.
#[test]
fn secrets_made_of_short_pieces_are_searched_as_a_whole() {
    let qpdf = qpdf_or_skip!();
    let cases = [
        ("600 123 456", "600 123 456"),
        ("PIN 482", "repetido PIN 482"),
        ("12 345 678 Z", "12345678Z"),
        ("Ana Paz Gil", "ANA PAZ GIL"),
        ("$9.50", "total $9.50"),
    ];
    for (secret, again) in cases {
        for keep_text in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let first = format!("BT /F1 14 Tf 20 250 Td ({secret}) Tj ET");
            let second = format!("BT /F1 14 Tf 20 100 Td ({again}) Tj ET");
            let input = named(dir.path(), &first, &[&second]);

            let done = redact_as(&qpdf, &input, &[name_area()], keep_text);

            assert!(
                notice(&done, "se ve o se lee en la página 2").is_some(),
                "{secret} {keep_text}: {:?}",
                done.notices
            );
            assert_eq!(read(output(&done), None).text, ["", ""], "{secret}");
        }
    }
}

#[test]
fn print_only_annotations_lost_by_keeping_text_are_announced() {
    let qpdf = qpdf_or_skip!();
    // `Print` y `NoView`.
    for (flags, expected) in [(36, true), (4, false), (2, false)] {
        let dir = tempfile::tempdir().unwrap();
        let mut two = Two::new();
        let first = two.page(SECRET_LINE, &[]);
        let second = two.page(&visible_page_two(""), &[]);
        let look = form(&mut two.d, "1 0 0 rg 0 0 300 300 re f", Dictionary::new());
        let stamp = two.d.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Stamp", "Rect" => rect(20, 20, 120, 120),
            "F" => flags, "AP" => dictionary! { "N" => look },
        });
        set(&mut two.d, second, "Annots", vec![stamp.into()]);
        let input = two.save(dir.path(), &[first, second], Dictionary::new());

        let done = redact(&qpdf, &input, &[line_area()]).unwrap();

        assert_eq!(
            notice(&done, "solo salían al imprimir").is_some(),
            expected,
            "{flags}: {:?}",
            done.notices
        );
    }
}
