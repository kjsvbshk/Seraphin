//! Una entrada hecha a mano por cada regla de PDF/A-2b de veraPDF (`PDFA-2B.xml`) que la conversión
//! dice cubrir. Para cada una:
//! - control: veraPDF da esa regla por incumplida en la entrada (así se sabe que el caso la toca);
//! - la conversión, o la arregla (y veraPDF da la copia por válida), o la rechaza con un motivo.
//!
//! Así la comprobación propia (`analyze::audit`) y veraPDF no pueden separarse sin que esto falle.
//! Necesita veraPDF (`scripts/fetch-verapdf.ps1`); sin él se salta, con `SP_REQUIRE_VERAPDF=1` falla.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use common::*;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use sp_core::ErrorCode;
use sp_docops::DocOp;

const ARIAL: &str = r"C:\Windows\Fonts\arial.ttf";
const SYMBOL: &str = r"C:\Windows\Fonts\symbol.ttf";
const SQUARE: &str = "0 0 1 rg 10 10 50 50 re f";

/// Qué tiene que pasar.
#[derive(Clone, Copy)]
enum Want {
    /// Se entrega y veraPDF la da por válida.
    Fixed,
    /// Se rechaza con un texto para el usuario que contiene esto.
    Refused(&'static str),
}

struct Case {
    /// veraPDF no la mira en la entrada (no llega a crear el objeto): sin control.
    no_control: bool,
    rule: &'static str,
    what: &'static str,
    want: Want,
    make: Box<dyn Fn(&Path)>,
}

fn case(
    rule: &'static str,
    what: &'static str,
    want: Want,
    make: impl Fn(&Path) + 'static,
) -> Case {
    Case {
        no_control: false,
        rule,
        what,
        want,
        make: Box::new(make),
    }
}

// --- Constructores -----------------------------------------------------------------------------

/// Un PDF de una página de 300×300 con `content` y `resources`; `tweak` ajusta el resto.
fn build(
    path: &Path,
    content: &str,
    resources: Dictionary,
    tweak: impl FnOnce(&mut Document, ObjectId, &mut Dictionary),
) {
    build_bytes(path, content.as_bytes().to_vec(), resources, tweak);
}

fn build_bytes(
    path: &Path,
    content: Vec<u8>,
    resources: Dictionary,
    tweak: impl FnOnce(&mut Document, ObjectId, &mut Dictionary),
) {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let page = d.new_object_id();
    let content = d.add_object(Stream::new(Dictionary::new(), content));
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
}

fn simple(path: &Path, tweak: impl FnOnce(&mut Document, ObjectId, &mut Dictionary)) {
    build(path, SQUARE, Dictionary::new(), tweak);
}

fn page_mut(d: &mut Document, page: ObjectId) -> &mut Dictionary {
    d.get_dictionary_mut(page).unwrap()
}

fn rect(x: i64, y: i64, w: i64, h: i64) -> Object {
    vec![x.into(), y.into(), (x + w).into(), (y + h).into()].into()
}

fn form(d: &mut Document, content: &str, resources: Option<Dictionary>) -> ObjectId {
    let mut dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
    };
    if let Some(r) = resources {
        dict.set("Resources", r);
    }
    d.add_object(Stream::new(dict, content.as_bytes().to_vec()))
}

fn helvetica() -> Dictionary {
    dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" }
}

/// Una cabecera de perfil ICC con la clase, el espacio y la versión dados (sin etiquetas).
fn icc(class: &[u8; 4], space: &[u8; 4], version: u8) -> Vec<u8> {
    let mut p = vec![0u8; 132];
    p[0..4].copy_from_slice(&132u32.to_be_bytes());
    p[8] = version;
    p[12..16].copy_from_slice(class);
    p[16..20].copy_from_slice(space);
    p[20..24].copy_from_slice(b"XYZ ");
    p[36..40].copy_from_slice(b"acsp");
    p
}

fn add_intent(d: &mut Document, catalog: &mut Dictionary, intents: Vec<Dictionary>) {
    let list: Vec<Object> = intents
        .into_iter()
        .map(|i| d.add_object(i).into())
        .collect();
    catalog.set("OutputIntents", list);
}

fn intent(s: &str, profile: ObjectId) -> Dictionary {
    dictionary! {
        "Type" => "OutputIntent", "S" => s,
        "OutputConditionIdentifier" => Object::string_literal("x"),
        "DestOutputProfile" => profile,
    }
}

fn profile(d: &mut Document, bytes: Vec<u8>, n: i64) -> ObjectId {
    d.add_object(Stream::new(dictionary! { "N" => n }, bytes))
}

fn arial() -> Vec<u8> {
    fs::read(ARIAL).unwrap()
}

/// Arial con una sola subtabla `cmap`, marcada (3,0).
fn only_symbol_cmap() -> Vec<u8> {
    let mut data = arial();
    let u16_at = |d: &[u8], at: usize| usize::from(u16::from_be_bytes([d[at], d[at + 1]]));
    let tables = u16_at(&data, 4);
    let cmap = (0..tables)
        .map(|i| 12 + 16 * i)
        .find(|&at| &data[at..at + 4] == b"cmap")
        .map(|at| {
            usize::try_from(u32::from_be_bytes(
                data[at + 8..at + 12].try_into().unwrap(),
            ))
            .unwrap()
        })
        .unwrap();
    data[cmap + 2..cmap + 4].copy_from_slice(&1u16.to_be_bytes());
    data[cmap + 4..cmap + 8].copy_from_slice(&[0, 3, 0, 0]);
    data
}

/// TrueType simple incrustada (todo el programa) para el código 65 («A»).
fn true_type(d: &mut Document, program: Vec<u8>, flags: i64, extra: Dictionary) -> ObjectId {
    let file = d.add_object(Stream::new(
        dictionary! { "Length1" => i64::try_from(program.len()).unwrap() },
        program,
    ));
    let descriptor = d.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => "ArialMT", "Flags" => flags,
        "FontBBox" => vec![(-665).into(), (-325).into(), 2000.into(), 1006.into()],
        "ItalicAngle" => 0, "Ascent" => 905, "Descent" => -212, "CapHeight" => 716,
        "StemV" => 80, "FontFile2" => file,
    });
    let mut font = dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "ArialMT",
        "FirstChar" => 65, "LastChar" => 65, "Widths" => vec![667.into()],
        "FontDescriptor" => descriptor,
    };
    for (k, v) in extra.iter() {
        font.set(k.clone(), v.clone());
    }
    d.add_object(font)
}

fn with_font(path: &Path, content: &str, font: impl FnOnce(&mut Document) -> ObjectId) {
    build(path, content, Dictionary::new(), |d, page, _| {
        let f = font(d);
        page_mut(d, page).set(
            "Resources",
            dictionary! { "Font" => dictionary! { "F1" => f } },
        );
    });
}

/// CID TrueType (Arial entera) con Identity-H.
fn cid(
    d: &mut Document,
    name: &str,
    w: Vec<Object>,
    extra_cid: Dictionary,
    descriptor_extra: Dictionary,
) -> ObjectId {
    let program = arial();
    let file = d.add_object(Stream::new(
        dictionary! { "Length1" => i64::try_from(program.len()).unwrap() },
        program,
    ));
    let mut descriptor = dictionary! {
        "Type" => "FontDescriptor", "FontName" => Object::Name(name.as_bytes().to_vec()), "Flags" => 32,
        "FontBBox" => vec![(-665).into(), (-325).into(), 2000.into(), 1006.into()],
        "ItalicAngle" => 0, "Ascent" => 905, "Descent" => -212, "CapHeight" => 716,
        "StemV" => 80, "FontFile2" => file,
    };
    for (k, v) in descriptor_extra.iter() {
        descriptor.set(k.clone(), v.clone());
    }
    let descriptor = d.add_object(descriptor);
    let mut cid = dictionary! {
        "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => Object::Name(name.as_bytes().to_vec()),
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::string_literal("Adobe"),
            "Ordering" => Object::string_literal("Identity"), "Supplement" => 0,
        },
        "FontDescriptor" => descriptor, "W" => w, "CIDToGIDMap" => "Identity",
    };
    for (k, v) in extra_cid.iter() {
        cid.set(k.clone(), v.clone());
    }
    let cid = d.add_object(cid);
    d.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => Object::Name(name.as_bytes().to_vec()),
        "Encoding" => "Identity-H", "DescendantFonts" => vec![cid.into()],
    })
}

fn w_a(width: i64) -> Vec<Object> {
    vec![36.into(), vec![width.into()].into()]
}

fn annotation(path: &Path, annot: Dictionary, form_field: bool) {
    simple(path, |d, page, catalog| {
        let mut annot = annot;
        annot.set("P", page);
        let id = d.add_object(annot);
        page_mut(d, page).set("Annots", vec![id.into()]);
        if form_field {
            catalog.set("AcroForm", dictionary! { "Fields" => vec![id.into()] });
        }
    });
}

fn appearance(d: &mut Document) -> ObjectId {
    form(d, "0 1 0 rg 0 0 40 20 re f", None)
}

fn annot_with_ap(d: &mut Document, subtype: &str) -> Dictionary {
    let ap = appearance(d);
    dictionary! {
        "Type" => "Annot", "Subtype" => subtype, "Rect" => rect(100, 100, 40, 20), "F" => 4,
        "AP" => dictionary! { "N" => ap },
    }
}

fn single_annot(path: &Path, make: impl FnOnce(&mut Document) -> Dictionary, form_field: bool) {
    simple(path, |d, page, catalog| {
        let mut annot = make(d);
        annot.set("P", page);
        let id = d.add_object(annot);
        page_mut(d, page).set("Annots", vec![id.into()]);
        if form_field {
            catalog.set("AcroForm", dictionary! { "Fields" => vec![id.into()] });
        }
    });
}

/// Un XMP en el catálogo con `xmp` tal cual.
fn with_xmp(path: &Path, xmp: Vec<u8>) {
    simple(path, |d, _, catalog| {
        let m = d.add_object(Stream::new(
            dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
            xmp,
        ));
        catalog.set("Metadata", m);
    });
}

fn xmp(attrs: &str, body: &str) -> String {
    format!(
        "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"{attrs}?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" xmlns:my=\"http://example.invalid/my/\">{body}</rdf:Description></rdf:RDF></x:xmpmeta>\n<?xpacket end=\"w\"?>"
    )
}

/// LZW mínimo: solo códigos literales de 9 bits (entradas cortas).
fn lzw(data: &[u8]) -> Vec<u8> {
    assert!(data.len() < 200);
    let codes: Vec<u16> = std::iter::once(256)
        .chain(data.iter().map(|&b| u16::from(b)))
        .chain(std::iter::once(257))
        .collect();
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in codes {
        acc = (acc << 9) | u32::from(c);
        bits += 9;
        while bits >= 8 {
            out.push(u8::try_from((acc >> (bits - 8)) & 0xFF).unwrap());
            bits -= 8;
        }
    }
    if bits > 0 {
        out.push(u8::try_from((acc << (8 - bits)) & 0xFF).unwrap());
    }
    out
}

/// Un PDF escrito a mano (objetos 1–4: catálogo, páginas, página y contenido). `edit` cambia el
/// texto antes de calcular nada que no deba cambiar: lo que rompa queda roto.
fn raw(path: &Path, header: &str, content_obj: &str, extra_info: &str, tail: &str) {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R >>".to_owned(),
        content_obj.to_owned(),
        format!("<< {extra_info} >>"),
    ];
    let mut out = header.as_bytes().to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for o in offsets {
        let _ = writeln!(table, "{o:010} 00000 n ");
    }
    out.extend(table.as_bytes());
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref}\n%%EOF\n{tail}",
            objects.len() + 1
        )
        .as_bytes(),
    );
    fs::write(path, out).unwrap();
}

const HEADER: &str = "%PDF-1.7\n%\u{E2}\u{E3}\u{CF}\u{D3}\n";

fn raw_content(stream_kw: &str, length: usize) -> String {
    format!("<< /Length {length} >>\n{stream_kw}{SQUARE}\nendstream")
}

fn raw_default(path: &Path) {
    raw(path, HEADER, &raw_content("stream\n", SQUARE.len()), "", "");
}

// --- Casos -------------------------------------------------------------------------------------

#[allow(clippy::too_many_lines)]
fn cases() -> Vec<Case> {
    use Want::{Fixed, Refused};
    vec![
        // 6.1 Estructura del archivo (qpdf la reescribe).
        case("6.1.2-1", "basura antes de la cabecera", Fixed, |p| {
            let mut bytes = Vec::new();
            raw_default(p);
            bytes.extend(b"basura\n");
            bytes.extend(fs::read(p).unwrap());
            fs::write(p, bytes).unwrap();
        }),
        case("6.1.2-2", "sin comentario binario", Fixed, |p| {
            raw(
                p,
                "%PDF-1.7\n",
                &raw_content("stream\n", SQUARE.len()),
                "",
                "",
            );
        }),
        case("6.1.3-1", "sin /ID", Fixed, |p| simple(p, |_, _, _| {})),
        case("6.1.3-3", "datos tras %%EOF", Fixed, |p| {
            raw(
                p,
                HEADER,
                &raw_content("stream\n", SQUARE.len()),
                "",
                "mas datos al final\n",
            );
        }),
        case("6.1.6-1", "cadena hexadecimal impar", Fixed, |p| {
            raw(
                p,
                HEADER,
                &raw_content("stream\n", SQUARE.len()),
                "/Title <414>",
                "",
            );
        }),
        case("6.1.7.1-1", "/Length incorrecto", Fixed, |p| {
            raw(
                p,
                HEADER,
                &raw_content("stream\n", SQUARE.len() + 7),
                "",
                "",
            );
        }),
        case("6.1.7.1-2", "stream seguido de CR", Fixed, |p| {
            raw(p, HEADER, &raw_content("stream\r", SQUARE.len()), "", "");
        }),
        case("6.1.7.1-3", "flujo con /F", Fixed, |p| {
            simple(p, |d, page, _| {
                let id = d
                    .get_dictionary(page)
                    .unwrap()
                    .get(b"Contents")
                    .unwrap()
                    .as_reference()
                    .unwrap();
                d.get_object_mut(id)
                    .unwrap()
                    .as_stream_mut()
                    .unwrap()
                    .dict
                    .set("FFilter", "FlateDecode");
            });
        }),
        case("6.1.7.2-1", "contenido en LZW", Fixed, |p| {
            build_bytes(
                p,
                lzw(SQUARE.as_bytes()),
                Dictionary::new(),
                |d, page, _| {
                    let id = d
                        .get_dictionary(page)
                        .unwrap()
                        .get(b"Contents")
                        .unwrap()
                        .as_reference()
                        .unwrap();
                    d.get_object_mut(id)
                        .unwrap()
                        .as_stream_mut()
                        .unwrap()
                        .dict
                        .set("Filter", "LZWDecode");
                },
            );
        }),
        case(
            "6.1.8-1",
            "nombre de tinta que no es UTF-8",
            Refused("UTF-8"),
            |p| {
                build(
                    p,
                    "/CS0 cs 1 scn 10 10 100 100 re f",
                    Dictionary::new(),
                    |d, page, _| {
                        let f = dictionary! { "FunctionType" => 2, "Domain" => vec![0.into(), 1.into()],
                        "C0" => vec![1.into(), 1.into(), 1.into()], "C1" => vec![1.into(), 0.into(), 0.into()], "N" => 1 };
                        let cs = d.add_object(Object::Array(vec![
                            "Separation".into(),
                            Object::Name(b"Rojo\xE9".to_vec()),
                            "DeviceRGB".into(),
                            f.into(),
                        ]));
                        page_mut(d, page).set(
                            "Resources",
                            dictionary! { "ColorSpace" => dictionary! { "CS0" => cs } },
                        );
                    },
                );
            },
        ),
        case(
            "6.1.10-1",
            "imagen en línea con LZW",
            Refused("imagen"),
            |p| {
                build_bytes(p, b"q 50 0 0 50 10 10 cm BI /W 1 /H 1 /CS /G /BPC 8 /F /LZW ID \x80\x0B\x60\x50 EI Q".to_vec(),
                Dictionary::new(), |_, _, _| {});
            },
        ),
        case("6.1.12-1", "/Perms con otra clave", Fixed, |p| {
            simple(p, |_, _, c| c.set("Perms", dictionary! { "Otra" => 1 }));
        }),
        case(
            "6.1.13-1",
            "entero enorme en el contenido",
            Refused("límites"),
            |p| {
                build(
                    p,
                    "3000000000 0 0 1 0 0 cm 0 0 1 rg 0 0 1 1 re f",
                    Dictionary::new(),
                    |_, _, _| {},
                );
            },
        ),
        case(
            "6.1.13-3",
            "cadena de más de 32767 bytes",
            Refused("límites"),
            |p| {
                let text = format!("BT /F1 1 Tf 0 0 Td ({}) Tj ET", "a".repeat(40_000));
                build(
                    p,
                    &text,
                    dictionary! { "Font" => dictionary! { "F1" => helvetica() } },
                    |_, _, _| {},
                );
            },
        ),
        case(
            "6.1.13-4",
            "nombre de más de 127 bytes",
            Refused("límites"),
            |p| {
                let name = "g".repeat(130);
                let mut states = Dictionary::new();
                states.set(
                    name.as_bytes().to_vec(),
                    dictionary! { "Type" => "ExtGState", "CA" => 1 },
                );
                build(
                    p,
                    &format!("/{name} gs {SQUARE}"),
                    dictionary! { "ExtGState" => states },
                    |_, _, _| {},
                );
            },
        ),
        case(
            "6.1.13-5",
            "real casi cero en el contenido",
            Refused("límites"),
            |p| {
                build(
                    p,
                    "0.00000000000000000000000000000000000000001 0 0 1 0 0 cm 0 0 1 rg 0 0 1 1 re f",
                    Dictionary::new(),
                    |_, _, _| {},
                );
            },
        ),
        case("6.1.13-8", "q anidado 29 veces", Refused("límites"), |p| {
            build(
                p,
                &format!("{}{SQUARE}{}", "q ".repeat(29), " Q".repeat(29)),
                Dictionary::new(),
                |_, _, _| {},
            );
        }),
        case(
            "6.1.13-9",
            "DeviceN de 33 tintas",
            Refused("límites"),
            |p| {
                let content = format!("/CS0 cs {}scn 10 10 50 50 re f", "0 ".repeat(33));
                build(p, &content, Dictionary::new(), |d, page, _| {
                    let names: Vec<Object> = (0..33)
                        .map(|i| Object::Name(format!("T{i}").into_bytes()))
                        .collect();
                    let f = d.add_object(Stream::new(
                        dictionary! { "FunctionType" => 4,
                        "Domain" => vec![0.into(); 66], "Range" => vec![0.into(), 1.into()] },
                        format!("{{ {} }}", "pop ".repeat(32)).into_bytes(),
                    ));
                    let cs = Object::Array(vec![
                        "DeviceN".into(),
                        names.into(),
                        "DeviceGray".into(),
                        f.into(),
                    ]);
                    page_mut(d, page).set(
                        "Resources",
                        dictionary! { "ColorSpace" => dictionary! { "CS0" => cs } },
                    );
                });
            },
        ),
        case("6.1.13-11", "CropBox de 1×1", Refused("página"), |p| {
            simple(p, |d, page, _| {
                page_mut(d, page).set("CropBox", rect(0, 0, 1, 1))
            });
        }),
        case("6.1.13-11", "TrimBox de 1×1", Fixed, |p| {
            simple(p, |d, page, _| {
                page_mut(d, page).set("TrimBox", rect(0, 0, 1, 1))
            });
        }),
        case("6.1.13-11", "MediaBox de 20000", Refused("página"), |p| {
            simple(p, |d, page, _| {
                page_mut(d, page).set("MediaBox", rect(0, 0, 20_000, 300))
            });
        }),
        // 6.2 Gráficos.
        case(
            "6.2.2-1",
            "operador desconocido",
            Refused("instrucciones"),
            |p| {
                build(
                    p,
                    &format!("{SQUARE} 1 raro"),
                    Dictionary::new(),
                    |_, _, _| {},
                );
            },
        ),
        case(
            "6.2.2-2",
            "formulario sin recursos con la fuente de la página",
            Fixed,
            |p| {
                build(p, "/X1 Do", Dictionary::new(), |d, page, _| {
                    let x = form(d, "BT /F1 24 Tf 20 200 Td (Hola) Tj ET", None);
                    page_mut(d, page).set("Resources", dictionary! {
                    "Font" => dictionary! { "F1" => helvetica() }, "XObject" => dictionary! { "X1" => x } });
                });
            },
        ),
        case(
            "6.2.2-2",
            "página que hereda /Resources del árbol de páginas",
            Fixed,
            |p| {
                build(
                    p,
                    "BT /F1 24 Tf 20 200 Td (Hola) Tj ET",
                    Dictionary::new(),
                    |d, page, _| {
                        page_mut(d, page).remove(b"Resources");
                        let tree = d
                            .get_dictionary(page)
                            .unwrap()
                            .get(b"Parent")
                            .unwrap()
                            .as_reference()
                            .unwrap();
                        d.get_dictionary_mut(tree).unwrap().set(
                            "Resources",
                            dictionary! { "Font" => dictionary! { "F1" => helvetica() } },
                        );
                    },
                );
            },
        ),
        case("6.2.3-1", "perfil de salida de escáner", Fixed, |p| {
            simple(p, |d, _, c| {
                let mut bytes = icc(b"scnr", b"RGB ", 2);
                bytes.truncate(132);
                let pr = profile(d, bytes, 3);
                add_intent(d, c, vec![intent("GTS_PDFA1", pr)]);
            });
        }),
        case(
            "6.2.3-2",
            "dos OutputIntent con perfiles distintos",
            Fixed,
            |p| {
                simple(p, |d, _, c| {
                    let a = profile(d, icc(b"mntr", b"RGB ", 2), 3);
                    let b = profile(d, icc(b"mntr", b"RGB ", 2), 3);
                    add_intent(d, c, vec![intent("GTS_PDFA1", a), intent("GTS_PDFX", b)]);
                });
            },
        ),
        case("6.2.3-3", "PDF/X con DestOutputProfileRef", Fixed, |p| {
            simple(p, |d, _, c| {
                let a = profile(d, icc(b"mntr", b"RGB ", 2), 3);
                let mut x = intent("GTS_PDFX", a);
                x.set("DestOutputProfileRef", dictionary! { "URLs" => vec![] });
                add_intent(d, c, vec![intent("GTS_PDFA1", a), x]);
            });
        }),
        case(
            "6.2.4.2-1",
            "ICCBased de clase abstracta",
            Refused("perfil"),
            |p| {
                build(
                    p,
                    "/CS0 cs 0 0 1 scn 10 10 50 50 re f",
                    Dictionary::new(),
                    |d, page, _| {
                        let pr = profile(d, icc(b"abst", b"RGB ", 2), 3);
                        page_mut(d, page).set(
                            "Resources",
                            dictionary! { "ColorSpace" => dictionary! {
                            "CS0" => vec!["ICCBased".into(), pr.into()] } },
                        );
                    },
                );
            },
        ),
        case("6.2.4.2-2", "ICCBased CMYK con OPM 1", Fixed, |p| {
            build(
                p,
                "/GS0 gs /CS0 cs 0 0 0 1 scn 10 10 50 50 re f",
                Dictionary::new(),
                |d, page, _| {
                    let mut s = Stream::new(
                        dictionary! { "N" => 4, "Alternate" => "DeviceCMYK" },
                        icc(b"prtr", b"CMYK", 2),
                    );
                    s.dict.set("Length", 132);
                    let pr = d.add_object(s);
                    page_mut(d, page).set("Resources", dictionary! {
                    "ColorSpace" => dictionary! { "CS0" => vec!["ICCBased".into(), pr.into()] },
                    "ExtGState" => dictionary! { "GS0" => dictionary! { "Type" => "ExtGState", "OP" => true, "op" => true, "OPM" => 1 } },
                });
                },
            );
        }),
        case(
            "6.2.4.3-2",
            "RGB con perfil de salida CMYK",
            Refused("RGB"),
            |p| {
                simple(p, |d, _, c| {
                    let pr = profile(d, icc(b"prtr", b"CMYK", 2), 4);
                    add_intent(d, c, vec![intent("GTS_PDFA1", pr)]);
                });
            },
        ),
        case("6.2.4.3-3", "DeviceCMYK", Refused("CMYK"), |p| {
            build(
                p,
                "0 0 0 1 k 10 10 50 50 re f",
                Dictionary::new(),
                |_, _, _| {},
            );
        }),
        case("6.2.4.3-4", "DeviceGray sin perfil", Fixed, |p| {
            build(p, "0.5 g 10 10 50 50 re f", Dictionary::new(), |_, _, _| {});
        }),
        case(
            "6.2.4.4-1",
            "DeviceN sin Colorants",
            Refused("tinta"),
            |p| {
                build(
                    p,
                    "/CS0 cs 1 scn 10 10 50 50 re f",
                    Dictionary::new(),
                    |d, page, _| {
                        let f = dictionary! { "FunctionType" => 2, "Domain" => vec![0.into(), 1.into()],
                        "C0" => vec![1.into()], "C1" => vec![0.into()], "N" => 1 };
                        let cs = Object::Array(vec![
                            "DeviceN".into(),
                            vec!["Oro".into()].into(),
                            "DeviceGray".into(),
                            f.into(),
                        ]);
                        page_mut(d, page).set(
                            "Resources",
                            dictionary! { "ColorSpace" => dictionary! { "CS0" => cs } },
                        );
                    },
                );
            },
        ),
        case(
            "6.2.4.4-2",
            "dos Separation con el mismo nombre y distinta alternativa",
            Refused("tinta"),
            |p| {
                build(
                    p,
                    "/CS0 cs 1 scn 10 10 50 50 re f /CS1 cs 1 scn 100 100 50 50 re f",
                    Dictionary::new(),
                    |d, page, _| {
                        let gray = dictionary! { "FunctionType" => 2, "Domain" => vec![0.into(), 1.into()],
                        "C0" => vec![1.into()], "C1" => vec![0.into()], "N" => 1 };
                        let rgb = dictionary! { "FunctionType" => 2, "Domain" => vec![0.into(), 1.into()],
                        "C0" => vec![1.into(), 1.into(), 1.into()], "C1" => vec![1.into(), 0.into(), 0.into()], "N" => 1 };
                        let a = Object::Array(vec![
                            "Separation".into(),
                            "Oro".into(),
                            "DeviceGray".into(),
                            gray.into(),
                        ]);
                        let b = Object::Array(vec![
                            "Separation".into(),
                            "Oro".into(),
                            "DeviceRGB".into(),
                            rgb.into(),
                        ]);
                        page_mut(d, page).set(
                            "Resources",
                            dictionary! { "ColorSpace" => dictionary! { "CS0" => a, "CS1" => b } },
                        );
                    },
                );
            },
        ),
        gs_case("6.2.5-1", "TR", dictionary! { "TR" => "Identity" }),
        gs_case(
            "6.2.5-2",
            "TR2 distinto de Default",
            dictionary! { "TR2" => "Identity" },
        ),
        gs_case("6.2.5-3", "HTP", dictionary! { "HTP" => vec![1.into()] }),
        gs_case(
            "6.2.5-4",
            "medio tono de tipo 6",
            dictionary! { "HT" => dictionary! { "Type" => "Halftone", "HalftoneType" => 6, "Width" => 1, "Height" => 1 } },
        ),
        gs_case(
            "6.2.5-5",
            "medio tono con HalftoneName",
            dictionary! { "HT" => dictionary! { "Type" => "Halftone", "HalftoneType" => 1, "Frequency" => 60, "Angle" => 45, "SpotFunction" => "Round", "HalftoneName" => Object::string_literal("x") } },
        ),
        gs_case(
            "6.2.5-6",
            "medio tono con TransferFunction",
            dictionary! { "HT" => dictionary! { "Type" => "Halftone", "HalftoneType" => 1, "Frequency" => 60, "Angle" => 45, "SpotFunction" => "Round", "TransferFunction" => "Identity" } },
        ),
        gs_case(
            "6.2.6-1",
            "RI no válido en el estado gráfico",
            dictionary! { "RI" => "Otro" },
        ),
        case(
            "6.2.6-1",
            "ri no válido en el contenido",
            Refused("imagen"),
            |p| {
                build(
                    p,
                    &format!("/Otro ri {SQUARE}"),
                    Dictionary::new(),
                    |_, _, _| {},
                );
            },
        ),
        image_case(
            "6.2.8-1",
            "imagen con Alternates",
            dictionary! { "Alternates" => vec![] },
            Fixed,
        ),
        image_case(
            "6.2.8-2",
            "imagen con OPI",
            dictionary! { "OPI" => dictionary! {} },
            Fixed,
        ),
        image_case(
            "6.2.8-3",
            "imagen interpolada",
            dictionary! { "Interpolate" => true },
            Fixed,
        ),
        image_case(
            "6.2.8-4",
            "imagen de 3 bits",
            dictionary! { "BitsPerComponent" => 3 },
            Refused("imagen"),
        ),
        case("6.2.8-5", "máscara de 8 bits", Refused("imagen"), |p| {
            build(
                p,
                "q 50 0 0 50 10 10 cm /I0 Do Q",
                Dictionary::new(),
                |d, page, _| {
                    let mask = d.add_object(Stream::new(
                        dictionary! { "Type" => "XObject", "Subtype" => "Image",
                        "Width" => 1, "Height" => 1, "ImageMask" => true, "BitsPerComponent" => 8 },
                        vec![0x80],
                    ));
                    let image = d.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Image",
                    "Width" => 1, "Height" => 1, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8, "Mask" => mask }, vec![0x80]));
                    page_mut(d, page).set(
                        "Resources",
                        dictionary! { "XObject" => dictionary! { "I0" => image } },
                    );
                },
            );
        }),
        case(
            "6.2.8-3",
            "imagen en línea interpolada",
            Refused("imagen"),
            |p| {
                build_bytes(
                    p,
                    b"q 50 0 0 50 10 10 cm BI /W 1 /H 1 /CS /G /BPC 8 /I true ID \x80 EI Q"
                        .to_vec(),
                    Dictionary::new(),
                    |_, _, _| {},
                );
            },
        ),
        image_case(
            "6.2.8.3-1",
            "JPEG 2000",
            dictionary! { "Filter" => "JPXDecode" },
            Refused("JPEG 2000"),
        ),
        form_case(
            "6.2.9-1",
            "formulario con OPI",
            dictionary! { "OPI" => dictionary! {} },
            Fixed,
        ),
        form_case(
            "6.2.9-1",
            "formulario con clave PS",
            dictionary! { "PS" => 1 },
            Fixed,
        ),
        form_case(
            "6.2.9-1",
            "formulario Subtype2 PS",
            dictionary! { "Subtype2" => "PS" },
            Refused("PostScript"),
        ),
        form_case(
            "6.2.9-2",
            "formulario de referencia",
            dictionary! { "Ref" => dictionary! { "F" => Object::string_literal("x.pdf"), "Page" => 0 } },
            Fixed,
        ),
        case(
            "6.2.9-3",
            "XObject PostScript",
            Refused("PostScript"),
            |p| {
                build(p, "/P0 Do", Dictionary::new(), |d, page, _| {
                    let ps = d.add_object(Stream::new(
                        dictionary! { "Type" => "XObject", "Subtype" => "PS" },
                        b"0 0 moveto".to_vec(),
                    ));
                    page_mut(d, page).set(
                        "Resources",
                        dictionary! { "XObject" => dictionary! { "P0" => ps } },
                    );
                });
            },
        ),
        gs_case_refused(
            "6.2.10-1",
            "modo de fusión inventado",
            dictionary! { "BM" => "Inventado" },
            "fusión",
        ),
        case(
            "6.2.10-2",
            "transparencia sin perfil de salida",
            Fixed,
            |p| {
                build(
                    p,
                    &format!("/G0 gs {SQUARE}"),
                    dictionary! { "ExtGState" => dictionary! {
                    "G0" => dictionary! { "Type" => "ExtGState", "ca" => 0.5 } } },
                    |d, page, _| {
                        page_mut(d, page).set("Group", dictionary! { "S" => "Transparency" });
                    },
                );
            },
        ),
        // 6.2.11 Fuentes.
        case("6.2.11.2-1", "fuente sin /Type", Fixed, |p| {
            with_font(p, "BT /F1 24 Tf 20 200 Td (Hola) Tj ET", |d| {
                let mut f = helvetica();
                f.remove(b"Type");
                d.add_object(f)
            });
        }),
        Case {
            no_control: true,
            ..case(
                "6.2.11.2-2",
                "fuente de tipo inventado",
                Refused("fuente"),
                |p| {
                    with_font(p, "BT /F1 24 Tf 20 200 Td (Hola) Tj ET", |d| {
                        d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Inventada", "BaseFont" => "Arial" })
                    });
                },
            )
        },
        case(
            "6.2.11.2-3",
            "fuente sin /BaseFont",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td (A) Tj ET", |d| {
                    let id = true_type(
                        d,
                        arial(),
                        32,
                        dictionary! { "Encoding" => "WinAnsiEncoding" },
                    );
                    d.get_dictionary_mut(id).unwrap().remove(b"BaseFont");
                    id
                });
            },
        ),
        case(
            "6.2.11.2-4",
            "TrueType incrustada sin FirstChar",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td (A) Tj ET", |d| {
                    let id = true_type(
                        d,
                        arial(),
                        32,
                        dictionary! { "Encoding" => "WinAnsiEncoding" },
                    );
                    d.get_dictionary_mut(id).unwrap().remove(b"FirstChar");
                    id
                });
            },
        ),
        case("6.2.11.2-6", "Widths más largo que LastChar", Fixed, |p| {
            with_font(p, "BT /F1 24 Tf 20 200 Td (A) Tj ET", |d| {
                true_type(
                    d,
                    arial(),
                    32,
                    dictionary! { "Encoding" => "WinAnsiEncoding", "Widths" => vec![667.into(), 667.into(), 722.into()] },
                )
            });
        }),
        case(
            "6.2.11.2-7",
            "FontFile3 de subtipo inventado",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td (A) Tj ET", |d| {
                    let file = d.add_object(Stream::new(
                        dictionary! { "Subtype" => "Inventado" },
                        b"x".to_vec(),
                    ));
                    let fd = d.add_object(dictionary! { "Type" => "FontDescriptor", "FontName" => "X", "Flags" => 32,
                    "FontBBox" => vec![0.into(), 0.into(), 1000.into(), 1000.into()], "ItalicAngle" => 0,
                    "Ascent" => 800, "Descent" => -200, "CapHeight" => 700, "StemV" => 80, "FontFile3" => file });
                    d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "X",
                    "FirstChar" => 65, "LastChar" => 65, "Widths" => vec![600.into()], "FontDescriptor" => fd,
                    "Encoding" => "WinAnsiEncoding" })
                });
            },
        ),
        case(
            "6.2.11.3.1-1",
            "CMap predefinida con CIDSystemInfo distinto",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td <0024> Tj ET", |d| {
                    let id = cid(d, "ArialMT", w_a(667), Dictionary::new(), Dictionary::new());
                    d.get_dictionary_mut(id)
                        .unwrap()
                        .set("Encoding", "UniJIS-UCS2-H");
                    id
                });
            },
        ),
        case("6.2.11.3.2-1", "CID TrueType sin CIDToGIDMap", Fixed, |p| {
            with_font(p, "BT /F1 24 Tf 20 200 Td <0024> Tj ET", |d| {
                let id = cid(d, "ArialMT", w_a(667), Dictionary::new(), Dictionary::new());
                let desc = d
                    .get_dictionary(id)
                    .unwrap()
                    .get(b"DescendantFonts")
                    .unwrap()
                    .as_array()
                    .unwrap()[0]
                    .as_reference()
                    .unwrap();
                d.get_dictionary_mut(desc).unwrap().remove(b"CIDToGIDMap");
                id
            });
        }),
        case(
            "6.2.11.3.3-1",
            "CMap sin incrustar ni predefinida",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td <0024> Tj ET", |d| {
                    let id = cid(d, "ArialMT", w_a(667), Dictionary::new(), Dictionary::new());
                    d.get_dictionary_mut(id)
                        .unwrap()
                        .set("Encoding", "MiCMapPropia");
                    id
                });
            },
        ),
        case(
            "6.2.11.3.3-2",
            "CMap incrustada con WMode distinto",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td <0024> Tj ET", |d| {
                    let id = cid(d, "ArialMT", w_a(667), Dictionary::new(), Dictionary::new());
                    let cmap = d.add_object(Stream::new(dictionary! { "Type" => "CMap", "CMapName" => "Propia", "WMode" => 1,
                    "CIDSystemInfo" => dictionary! { "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0 } },
                    b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Propia def /WMode 0 def 1 begincodespacerange <0000> <FFFF> endcodespacerange 1 begincidrange <0000> <FFFF> 0 endcidrange endcmap CMapName currentdict /CMap defineresource pop end end".to_vec()));
                    d.get_dictionary_mut(id).unwrap().set("Encoding", cmap);
                    id
                });
            },
        ),
        case("6.2.11.4.1-1", "Helvetica sin incrustar", Fixed, |p| {
            with_font(p, "BT /F1 24 Tf 20 200 Td (Hola) Tj ET", |d| {
                d.add_object(helvetica())
            });
        }),
        case(
            "6.2.11.4.1-1",
            "fuente que no está en el equipo",
            Refused("NoExiste"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td (Hola) Tj ET", |d| {
                    d.add_object(dictionary! {
                "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "NoExiste", "Encoding" => "WinAnsiEncoding" })
                });
            },
        ),
        case(
            "6.2.11.4.1-1",
            "fuentes en un diccionario /Font indirecto",
            Fixed,
            |p| {
                build(
                    p,
                    "BT /F1 24 Tf 20 200 Td (Hola) Tj ET",
                    Dictionary::new(),
                    |d, page, _| {
                        let fonts = d.add_object(dictionary! { "F1" => helvetica() });
                        page_mut(d, page).set("Resources", dictionary! { "Font" => fonts });
                    },
                );
            },
        ),
        case("6.2.11.4.1-2", "CID sin glifo", Refused("fuente"), |p| {
            with_font(p, "BT /F1 24 Tf 20 200 Td <FFF0> Tj ET", |d| {
                cid(
                    d,
                    "ArialMT",
                    vec![65520.into(), vec![500.into()].into()],
                    Dictionary::new(),
                    Dictionary::new(),
                )
            });
        }),
        case(
            "6.2.11.4.2-2",
            "CIDSet que no lista los glifos",
            Fixed,
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td <0024> Tj ET", |d| {
                    let set = d.add_object(Stream::new(Dictionary::new(), vec![0x80]));
                    cid(
                        d,
                        "ABCDEF+ArialMT",
                        w_a(667),
                        Dictionary::new(),
                        dictionary! { "CIDSet" => set },
                    )
                });
            },
        ),
        case(
            "6.2.11.5-1",
            "ancho distinto del programa (TrueType)",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td (A) Tj ET", |d| {
                    true_type(
                        d,
                        arial(),
                        32,
                        dictionary! { "Encoding" => "WinAnsiEncoding", "Widths" => vec![700.into()] },
                    )
                });
            },
        ),
        case(
            "6.2.11.5-1",
            "ancho distinto del programa (CID)",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td <0024> Tj ET", |d| {
                    cid(d, "ArialMT", w_a(700), Dictionary::new(), Dictionary::new())
                });
            },
        ),
        case(
            "6.2.11.6-1",
            "no simbólica con solo la cmap (3,0)",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td (A) Tj ET", |d| {
                    true_type(
                        d,
                        only_symbol_cmap(),
                        32,
                        dictionary! { "Encoding" => "WinAnsiEncoding" },
                    )
                });
            },
        ),
        case(
            "6.2.11.6-2",
            "no simbólica con StandardEncoding",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td (A) Tj ET", |d| {
                    true_type(
                        d,
                        arial(),
                        32,
                        dictionary! { "Encoding" => "StandardEncoding" },
                    )
                });
            },
        ),
        case(
            "6.2.11.6-3",
            "simbólica con /Encoding",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td (A) Tj ET", |d| {
                    true_type(
                        d,
                        arial(),
                        4,
                        dictionary! { "Encoding" => "WinAnsiEncoding" },
                    )
                });
            },
        ),
        case(
            "6.2.11.6-4",
            "simbólica sin cmap (3,0)",
            Refused("fuente"),
            |p| {
                with_font(p, "BT /F1 24 Tf 20 200 Td (A) Tj ET", |d| {
                    true_type(d, arial(), 4, Dictionary::new())
                });
            },
        ),
        case("6.2.11.8-1", "texto con .notdef", Refused("fuente"), |p| {
            with_font(p, "BT /F1 24 Tf 20 200 Td (A) Tj ET", |d| {
                true_type(
                    d,
                    arial(),
                    32,
                    dictionary! { "Encoding" => dictionary! {
                    "BaseEncoding" => "WinAnsiEncoding", "Differences" => vec![65.into(), ".notdef".into()] } },
                )
            });
        }),
        // 6.3 Anotaciones.
        case("6.3.1-1", "anotación Movie", Fixed, |p| {
            single_annot(p, |d| annot_with_ap(d, "Movie"), false);
        }),
        case("6.3.2-1", "anotación sin /F", Fixed, |p| {
            single_annot(
                p,
                |d| {
                    let mut a = annot_with_ap(d, "Square");
                    a.remove(b"F");
                    a
                },
                false,
            );
        }),
        case("6.3.2-2", "anotación oculta", Fixed, |p| {
            single_annot(
                p,
                |d| {
                    let mut a = annot_with_ap(d, "Square");
                    a.set("F", 6);
                    a
                },
                false,
            );
        }),
        case("6.3.3-1", "anotación sin apariencia", Fixed, |p| {
            annotation(
                p,
                dictionary! { "Type" => "Annot", "Subtype" => "Square", "Rect" => rect(100, 100, 40, 20),
                "F" => 4, "C" => vec![1.into(), 0.into(), 0.into()] },
                false,
            );
        }),
        case("6.3.3-2", "apariencia con /D", Fixed, |p| {
            single_annot(
                p,
                |d| {
                    let mut a = annot_with_ap(d, "Square");
                    let down = appearance(d);
                    a.get_mut(b"AP")
                        .unwrap()
                        .as_dict_mut()
                        .unwrap()
                        .set("D", down);
                    a
                },
                false,
            );
        }),
        case("6.3.3-3", "botón con /N flujo", Fixed, |p| {
            single_annot(
                p,
                |d| {
                    let mut a = annot_with_ap(d, "Widget");
                    a.set("FT", "Btn");
                    a.set("Ff", 65536);
                    a.set("T", Object::string_literal("b"));
                    a
                },
                true,
            );
        }),
        case("6.3.3-4", "cuadrado con /N diccionario", Fixed, |p| {
            single_annot(
                p,
                |d| {
                    let ap = appearance(d);
                    dictionary! { "Type" => "Annot", "Subtype" => "Square", "Rect" => rect(100, 100, 40, 20), "F" => 4,
                    "AS" => "On", "AP" => dictionary! { "N" => dictionary! { "On" => ap } } }
                },
                false,
            );
        }),
        // 6.4 Formularios.
        case("6.4.1-1", "widget con /A", Fixed, |p| {
            single_annot(
                p,
                |d| {
                    let ap = appearance(d);
                    dictionary! { "Type" => "Annot", "Subtype" => "Widget", "FT" => "Btn", "Ff" => 65536,
                    "T" => Object::string_literal("boton"), "F" => 4, "Rect" => rect(100, 100, 40, 20),
                    "AP" => dictionary! { "N" => dictionary! { "On" => ap } }, "AS" => "On",
                    "A" => dictionary! { "S" => "URI", "URI" => Object::string_literal("https://example.invalid") } }
                },
                true,
            );
        }),
        case("6.4.1-2", "campo con /AA", Fixed, |p| {
            simple(p, |d, page, c| {
                let ap = appearance(d);
                let parent = d.new_object_id();
                let kid = d.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Widget", "Parent" => parent, "P" => page,
                    "F" => 4, "Rect" => rect(100, 100, 40, 20), "AP" => dictionary! { "N" => ap } });
                d.objects.insert(parent, dictionary! { "FT" => "Tx", "T" => Object::string_literal("campo"), "Kids" => vec![kid.into()],
                    "AA" => dictionary! { "K" => dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("1") } } }.into());
                page_mut(d, page).set("Annots", vec![kid.into()]);
                c.set("AcroForm", dictionary! { "Fields" => vec![parent.into()] });
            });
        }),
        case("6.4.1-3", "NeedAppearances", Fixed, |p| {
            simple(p, |_, _, c| {
                c.set(
                    "AcroForm",
                    dictionary! { "Fields" => vec![], "NeedAppearances" => true },
                )
            });
        }),
        case("6.4.2-1", "XFA", Fixed, |p| {
            simple(p, |_, _, c| {
                c.set(
                    "AcroForm",
                    dictionary! { "Fields" => vec![], "XFA" => Object::string_literal("<xdp/>") },
                )
            });
        }),
        case("6.4.2-2", "NeedsRendering", Refused("XFA"), |p| {
            simple(p, |_, _, c| c.set("NeedsRendering", true));
        }),
        // 6.5 Acciones.
        case("6.5.1-1", "enlace con Launch", Fixed, |p| {
            annotation(
                p,
                dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => rect(10, 10, 50, 20), "F" => 4,
                "A" => dictionary! { "S" => "Launch", "F" => Object::string_literal("calc.exe") } },
                false,
            );
        }),
        case("6.5.1-1", "acción de tipo inventado", Fixed, |p| {
            simple(p, |_, _, c| {
                c.set("OpenAction", dictionary! { "S" => "Inventada" })
            });
        }),
        case("6.5.1-2", "acción con nombre Print", Fixed, |p| {
            simple(p, |_, _, c| {
                c.set("OpenAction", dictionary! { "S" => "Named", "N" => "Print" })
            });
        }),
        case("6.5.2-1", "catálogo con /AA", Fixed, |p| {
            simple(p, |_, _, c| {
                c.set("AA", dictionary! { "WC" => dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("1") } })
            });
        }),
        case("6.5.2-2", "página con /AA", Fixed, |p| {
            simple(p, |d, page, _| {
                page_mut(d, page).set(
                    "AA",
                    dictionary! { "O" => dictionary! { "S" => "Named", "N" => "NextPage" } },
                )
            });
        }),
        // 6.6 Metadatos.
        case("6.6.2.1-1", "sin metadatos", Fixed, |p| {
            simple(p, |_, _, _| {})
        }),
        case("6.6.2.1-2", "XMP con atributo bytes", Fixed, |p| {
            with_xmp(
                p,
                xmp(
                    " bytes=\"10\"",
                    "<pdfaid:part>2</pdfaid:part><pdfaid:conformance>B</pdfaid:conformance>",
                )
                .into_bytes(),
            );
        }),
        case("6.6.2.1-3", "XMP con atributo encoding", Fixed, |p| {
            with_xmp(
                p,
                xmp(
                    " encoding=\"UTF-8\"",
                    "<pdfaid:part>2</pdfaid:part><pdfaid:conformance>B</pdfaid:conformance>",
                )
                .into_bytes(),
            );
        }),
        case("6.6.2.1-4", "XMP mal formado", Fixed, |p| {
            with_xmp(p, b"<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta><rdf:RDF><sin cerrar".to_vec());
        }),
        case(
            "6.6.2.3.1-1",
            "propiedad sin esquema de extensión",
            Fixed,
            |p| {
                with_xmp(p, xmp("", "<pdfaid:part>2</pdfaid:part><pdfaid:conformance>B</pdfaid:conformance><my:Cosa>x</my:Cosa>").into_bytes());
            },
        ),
        case("6.6.4-2", "pdfaid:part 1", Fixed, |p| {
            with_xmp(
                p,
                xmp(
                    "",
                    "<pdfaid:part>1</pdfaid:part><pdfaid:conformance>B</pdfaid:conformance>",
                )
                .into_bytes(),
            );
        }),
        // 6.8 Adjuntos.
        case("6.8-5", "adjunto que no es PDF/A", Fixed, |p| {
            simple(p, |d, _, c| {
                let data = d.add_object(Stream::new(
                    dictionary! { "Type" => "EmbeddedFile" },
                    b"hola".to_vec(),
                ));
                let spec = d.add_object(
                    dictionary! { "Type" => "Filespec", "F" => Object::string_literal("a.txt"),
                    "UF" => Object::string_literal("a.txt"), "EF" => dictionary! { "F" => data } },
                );
                c.set("Names", dictionary! { "EmbeddedFiles" => dictionary! { "Names" => vec![Object::string_literal("a.txt"), spec.into()] } });
            });
        }),
        // 6.9 Capas.
        oc_case(
            "6.9-1",
            "configuración sin nombre",
            |g| dictionary! { "Order" => vec![g.into()] },
            None,
        ),
        oc_case(
            "6.9-2",
            "nombres de configuración repetidos",
            |g| dictionary! { "Name" => Object::string_literal("V"), "Order" => vec![g.into()] },
            Some(dictionary! { "Name" => Object::string_literal("V") }),
        ),
        oc_case(
            "6.9-3",
            "Order sin todas las capas",
            |_| dictionary! { "Name" => Object::string_literal("V"), "Order" => vec![] },
            None,
        ),
        oc_case(
            "6.9-4",
            "configuración con /AS",
            |g| {
                dictionary! { "Name" => Object::string_literal("V"),
                "AS" => vec![dictionary! { "Event" => "View", "OCGs" => vec![g.into()], "Category" => vec!["View".into()] }.into()] }
            },
            None,
        ),
        // 6.10 y 6.11.
        case("6.10-1", "AlternatePresentations", Fixed, |p| {
            simple(p, |_, _, c| {
                c.set(
                    "Names",
                    dictionary! { "AlternatePresentations" => dictionary! { "Names" => vec![] } },
                )
            });
        }),
        case("6.10-2", "PresSteps", Fixed, |p| {
            simple(p, |d, page, _| {
                page_mut(d, page).set("PresSteps", dictionary! { "Type" => "NavNode" })
            });
        }),
        case("6.11-1", "Requirements", Fixed, |p| {
            simple(p, |_, _, c| {
                c.set(
                    "Requirements",
                    vec![
                        dictionary! { "Type" => "Requirement", "S" => "EnableJavaScripts" }.into(),
                    ],
                )
            });
        }),
    ]
}

fn gs_case(rule: &'static str, what: &'static str, extra: Dictionary) -> Case {
    case(rule, what, Want::Fixed, move |p| {
        let mut g = dictionary! { "Type" => "ExtGState" };
        for (k, v) in extra.iter() {
            g.set(k.clone(), v.clone());
        }
        build(
            p,
            &format!("/G0 gs {SQUARE}"),
            dictionary! { "ExtGState" => dictionary! { "G0" => g } },
            |_, _, _| {},
        );
    })
}

fn gs_case_refused(
    rule: &'static str,
    what: &'static str,
    extra: Dictionary,
    why: &'static str,
) -> Case {
    case(rule, what, Want::Refused(why), move |p| {
        let mut g = dictionary! { "Type" => "ExtGState" };
        for (k, v) in extra.iter() {
            g.set(k.clone(), v.clone());
        }
        build(
            p,
            &format!("/G0 gs {SQUARE}"),
            dictionary! { "ExtGState" => dictionary! { "G0" => g } },
            |_, _, _| {},
        );
    })
}

fn image_case(rule: &'static str, what: &'static str, extra: Dictionary, want: Want) -> Case {
    case(rule, what, want, move |p| {
        build(
            p,
            "q 50 0 0 50 10 10 cm /I0 Do Q",
            Dictionary::new(),
            |d, page, _| {
                let mut dict = dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
                "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 };
                for (k, v) in extra.iter() {
                    if matches!(v, Object::Null) {
                        dict.remove(k);
                    } else {
                        dict.set(k.clone(), v.clone());
                    }
                }
                let image = d.add_object(Stream::new(dict, vec![0x80]));
                page_mut(d, page).set(
                    "Resources",
                    dictionary! { "XObject" => dictionary! { "I0" => image } },
                );
            },
        );
    })
}

fn form_case(rule: &'static str, what: &'static str, extra: Dictionary, want: Want) -> Case {
    case(rule, what, want, move |p| {
        build(p, "/X0 Do", Dictionary::new(), |d, page, _| {
            let x = form(d, SQUARE, Some(Dictionary::new()));
            let dict = &mut d.get_object_mut(x).unwrap().as_stream_mut().unwrap().dict;
            for (k, v) in extra.iter() {
                dict.set(k.clone(), v.clone());
            }
            page_mut(d, page).set(
                "Resources",
                dictionary! { "XObject" => dictionary! { "X0" => x } },
            );
        });
    })
}

fn oc_case(
    rule: &'static str,
    what: &'static str,
    default: fn(ObjectId) -> Dictionary,
    other: Option<Dictionary>,
) -> Case {
    case(rule, what, Want::Fixed, move |p| {
        let other = other.clone();
        build(
            p,
            &format!("/OC /L0 BDC {SQUARE} EMC"),
            Dictionary::new(),
            |d, page, c| {
                let g = d.add_object(
                    dictionary! { "Type" => "OCG", "Name" => Object::string_literal("Capa") },
                );
                page_mut(d, page).set(
                    "Resources",
                    dictionary! { "Properties" => dictionary! { "L0" => g } },
                );
                let mut oc = dictionary! { "OCGs" => vec![g.into()], "D" => default(g) };
                if let Some(o) = other {
                    oc.set("Configs", vec![o.into()]);
                }
                c.set("OCProperties", oc);
            },
        );
    })
}

// --- La prueba ---------------------------------------------------------------------------------

#[test]
fn every_covered_rule_is_fixed_or_refused() {
    let q = qpdf_or_skip!();
    let Some(v) = verapdf() else { return };
    if !Path::new(ARIAL).is_file() || !Path::new(SYMBOL).is_file() {
        eprintln!("SKIP: sin Arial o Symbol");
        return;
    }
    let only = std::env::var("SP_PDFA_RULE").ok();
    let tmp = tempfile::tempdir().unwrap();
    let mut failures = Vec::new();
    for (i, c) in cases().into_iter().enumerate() {
        if only.as_deref().is_some_and(|o| !c.rule.starts_with(o)) {
            continue;
        }
        let dir = tmp.path().join(i.to_string());
        fs::create_dir(&dir).unwrap();
        let input = dir.join("entrada.pdf");
        (c.make)(&input);
        let label = format!("{} ({})", c.rule, c.what);
        // Control: la entrada incumple la regla.
        match failed_rules(&v, &input) {
            Some(rules) if rules.iter().any(|r| r == c.rule) => {}
            _ if c.no_control => {}
            other => failures.push(format!("{label}: control, veraPDF dice {other:?}")),
        }
        let result = exec(&q, &DocOp::PdfA, &input, None);
        match (c.want, result) {
            (Want::Fixed, Ok(outcome)) => match failed_rules(&v, output(&outcome)) {
                Some(rules) if rules.is_empty() => eprintln!("OK {label}: arreglado"),
                other => failures.push(format!("{label}: entregado y veraPDF dice {other:?}")),
            },
            (Want::Refused(why), Err(e))
                if e.code == ErrorCode::Unsupported
                    && e.user_detail
                    && e.detail.as_deref().is_some_and(|d| d.contains(why)) =>
            {
                eprintln!("OK {label}: rechazado ({})", e.detail.unwrap_or_default());
            }
            (want, Ok(outcome)) => {
                let rules = failed_rules(&v, output(&outcome));
                failures.push(format!(
                    "{label}: se esperaba {} y se entregó (veraPDF {rules:?})",
                    match want {
                        Want::Fixed => "arreglo".to_owned(),
                        Want::Refused(w) => format!("rechazo «{w}»"),
                    }
                ));
            }
            (_, Err(e)) => failures.push(format!("{label}: error {e:?}")),
        }
        fs::remove_dir_all(&dir).unwrap();
    }
    assert!(
        failures.is_empty(),
        "{} fallos:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
