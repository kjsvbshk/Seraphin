//! Rellenar formularios. Cada copia se relee con `list_fields` y lo que enseña se mira con PDFium:
//! se funde con qpdf una copia de la salida y se lee y se dibuja lo que queda en cada recuadro.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use common::{ctx, encrypt, exec, exec_with, name, output, pdfium, spec, try_read, write};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat, dictionary};
use pdfium_render::prelude::{PdfRect, Pdfium};
use sp_core::{CancelToken, ErrorCode, JobCtx, SpError};
use sp_docops::{DocOp, Field, FieldKind, list_fields};
use sp_organize::Qpdf;

fn utf16(text: &str) -> Object {
    let mut bytes = vec![0xFE, 0xFF];
    bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    Object::String(bytes, StringFormat::Hexadecimal)
}

type Rect = [i64; 4];

const NOMBRE: Rect = [20, 700, 280, 724];
const NOTAS: Rect = [20, 600, 280, 680];
const CORTO: Rect = [20, 560, 280, 584];
const FIJO: Rect = [20, 520, 280, 544];
const ACEPTO: Rect = [20, 480, 44, 504];
const ROJO: Rect = [60, 480, 84, 504];
const AZUL: Rect = [100, 480, 124, 504];
const TALLA_S: Rect = [140, 480, 164, 504];
const TALLA_M: Rect = [180, 480, 204, 504];
const SIN_DIBUJO: Rect = [220, 480, 244, 504];
const PAIS: Rect = [20, 440, 280, 464];
const OTROS: Rect = [20, 360, 280, 430];
const LIBRE: Rect = [20, 320, 280, 344];
const REPETIDO: Rect = [20, 280, 140, 304];
const CIUDAD: Rect = [20, 240, 280, 264];
const DOBLE_A: Rect = [20, 200, 140, 224];
const DOBLE_B: Rect = [160, 200, 280, 224];
const ESTRECHO: Rect = [20, 160, 80, 184];

#[derive(Default)]
struct Extra {
    xfa: bool,
    needs_rendering: bool,
    need_appearances: bool,
    /// Valor previo del campo `nombre`.
    previous: Option<&'static str>,
    /// Programa TrueType sin dibujos con el que se escribe `nombre`.
    blank_font: Option<Vec<u8>>,
    /// `/DA` del formulario; los campos sin el suyo usan este.
    form_appearance: Option<&'static str>,
    /// Valor previo del campo `estrecho`.
    narrow: Option<&'static str>,
}

struct Builder {
    d: Document,
    resources: Dictionary,
    pages: [ObjectId; 2],
    annots: [Vec<Object>; 2],
    fields: Vec<Object>,
}

impl Builder {
    fn mark(&mut self, filled: bool) -> ObjectId {
        let content: &[u8] = if filled {
            b"0 g 4 4 16 16 re f"
        } else {
            b"0.5 G 1 1 22 22 re S"
        };
        self.d.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "BBox" => vec![0.into(), 0.into(), 24.into(), 24.into()],
            },
            content.to_vec(),
        ))
    }

    fn widget(&mut self, page: usize, rect: Rect) -> Dictionary {
        dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "F" => 4, "P" => self.pages[page],
            "Rect" => rect.iter().map(|&n| n.into()).collect::<Vec<Object>>(),
        }
    }

    fn place(&mut self, page: usize, dict: Dictionary) -> ObjectId {
        let id = self.d.add_object(dict);
        self.annots[page].push(id.into());
        id
    }

    /// Campo y widget en un solo objeto.
    fn field(&mut self, rect: Rect, name: &str, kind: &str, extra: Dictionary) -> ObjectId {
        let mut dict = self.widget(0, rect);
        dict.set("FT", kind);
        dict.set("T", Object::string_literal(name));
        for (key, value) in &extra {
            dict.set(key.clone(), value.clone());
        }
        let id = self.place(0, dict);
        self.fields.push(id.into());
        id
    }

    fn button(&mut self, rect: Rect, state: &str, on: bool) -> Dictionary {
        let mut dict = self.widget(0, rect);
        let (yes, no) = (self.mark(true), self.mark(false));
        dict.set(
            "AP",
            dictionary! { "N" => dictionary! { state => yes, "Off" => no } },
        );
        dict.set("AS", if on { state } else { "Off" });
        dict
    }

    /// Campo padre con varios widgets.
    fn group(&mut self, name: &str, kind: &str, extra: Dictionary, kids: Vec<(usize, Dictionary)>) {
        let parent = self.d.new_object_id();
        let mut ids: Vec<Object> = Vec::new();
        for (page, mut dict) in kids {
            dict.set("Parent", parent);
            ids.push(self.place(page, dict).into());
        }
        let mut dict =
            dictionary! { "FT" => kind, "T" => Object::string_literal(name), "Kids" => ids };
        for (key, value) in &extra {
            dict.set(key.clone(), value.clone());
        }
        self.d.objects.insert(parent, dict.into());
        self.fields.push(parent.into());
    }
}

fn form(path: &Path, extra: &Extra) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let font = d.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let dingbats = d.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "ZapfDingbats" },
    );
    let mut fonts = dictionary! { "Helv" => font, "ZaDb" => dingbats };
    if let Some(program) = &extra.blank_font {
        let file = d.add_object(Stream::new(
            dictionary! { "Length1" => i64::try_from(program.len()).unwrap() },
            program.clone(),
        ));
        let descriptor = d.add_object(dictionary! {
            "Type" => "FontDescriptor", "FontName" => "ABCDEF+Arial", "Flags" => 32,
            "FontBBox" => vec![(-665).into(), (-325).into(), 2000.into(), 1006.into()],
            "ItalicAngle" => 0, "Ascent" => 905, "Descent" => -212, "CapHeight" => 716,
            "StemV" => 80, "FontFile2" => file,
        });
        let blank = d.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "ABCDEF+Arial",
            "FirstChar" => 32, "LastChar" => 255, "Encoding" => "WinAnsiEncoding",
            "Widths" => (32..256).map(|_| 500.into()).collect::<Vec<Object>>(),
            "FontDescriptor" => descriptor,
        });
        fonts.set("Hueca", blank);
    }
    let resources = dictionary! { "Font" => fonts };
    let pages = [d.new_object_id(), d.new_object_id()];
    let mut b = Builder {
        d,
        resources,
        pages,
        annots: [Vec::new(), Vec::new()],
        fields: Vec::new(),
    };

    let mut nombre = dictionary! { "TU" => utf16("Tu nombre") };
    if let Some(previous) = extra.previous {
        nombre.set("V", utf16(previous));
    }
    if extra.blank_font.is_some() && extra.form_appearance.is_none() {
        nombre.set("DA", Object::string_literal("/Hueca 12 Tf 0 g"));
    }
    b.field(NOMBRE, "nombre", "Tx", nombre);
    b.field(NOTAS, "notas", "Tx", dictionary! { "Ff" => 1 << 12 });
    b.field(CORTO, "corto", "Tx", dictionary! { "MaxLen" => 5 });
    b.field(
        FIJO,
        "fijo",
        "Tx",
        dictionary! { "Ff" => 1, "V" => utf16("intocable") },
    );
    let acepto = b.button(ACEPTO, "Si", false);
    let mut acepto_extra = acepto.clone();
    acepto_extra.set("FT", "Btn");
    acepto_extra.set("T", Object::string_literal("acepto"));
    acepto_extra.set("V", "Off");
    let id = b.place(0, acepto_extra);
    b.fields.push(id.into());
    let kids = vec![
        (0, b.button(ROJO, "rojo", true)),
        (0, b.button(AZUL, "azul", false)),
    ];
    b.group(
        "color",
        "Btn",
        dictionary! { "Ff" => 1 << 15, "V" => "rojo" },
        kids,
    );
    let kids = vec![
        (0, b.button(TALLA_S, "0", false)),
        (0, b.button(TALLA_M, "1", false)),
    ];
    let sizes: Vec<Object> = vec![utf16("pequeña"), utf16("mediana")];
    b.group(
        "talla",
        "Btn",
        dictionary! { "Ff" => 1 << 15, "Opt" => sizes },
        kids,
    );
    b.field(SIN_DIBUJO, "suelta", "Btn", Dictionary::new());
    let countries: Vec<Object> = [("es", "España"), ("co", "Colombia"), ("mx", "México")]
        .iter()
        .map(|(value, shown)| Object::Array(vec![utf16(value), utf16(shown)]))
        .collect();
    b.field(
        PAIS,
        "pais",
        "Ch",
        dictionary! { "Ff" => 1 << 17, "Opt" => countries.clone(), "V" => utf16("es"), "I" => vec![0.into()] },
    );
    let many: Vec<Object> = (0..30).map(|i| utf16(&format!("opción{i}"))).collect();
    b.field(
        OTROS,
        "otros",
        "Ch",
        dictionary! { "Ff" => 1 << 21, "Opt" => many },
    );
    b.field(
        LIBRE,
        "libre",
        "Ch",
        dictionary! { "Ff" => (1 << 17) | (1 << 18), "Opt" => countries },
    );
    let kids = vec![(0, b.widget(0, REPETIDO)), (1, b.widget(1, REPETIDO))];
    b.group("repetido", "Tx", Dictionary::new(), kids);
    // Jerárquico: `persona.ciudad`.
    let persona = b.d.new_object_id();
    let mut ciudad = b.widget(0, CIUDAD);
    ciudad.set("T", Object::string_literal("ciudad"));
    ciudad.set("Parent", persona);
    let ciudad = b.place(0, ciudad);
    b.d.objects.insert(
        persona,
        dictionary! { "T" => Object::string_literal("persona"), "FT" => "Tx", "Kids" => vec![ciudad.into()] }
            .into(),
    );
    b.fields.push(persona.into());
    // Dos campos sueltos con el mismo nombre.
    b.field(DOBLE_A, "doble", "Tx", Dictionary::new());
    b.field(DOBLE_B, "doble", "Tx", Dictionary::new());
    let mut narrow = Dictionary::new();
    if let Some(value) = extra.narrow {
        narrow.set("V", utf16(value));
    }
    b.field(ESTRECHO, "estrecho", "Tx", narrow);
    // No se listan: firma vacía, botón de acción, contraseña y oculto.
    b.field([0, 0, 1, 1], "firma", "Sig", Dictionary::new());
    b.field(
        [20, 100, 80, 120],
        "enviar",
        "Btn",
        dictionary! { "Ff" => 1 << 16 },
    );
    b.field(
        [100, 100, 160, 120],
        "clave",
        "Tx",
        dictionary! { "Ff" => 1 << 13 },
    );
    b.field(
        [180, 100, 240, 120],
        "oculto",
        "Tx",
        dictionary! { "F" => 2 },
    );

    let Builder {
        mut d,
        resources,
        pages,
        annots,
        fields,
    } = b;
    for (id, annots) in pages.into_iter().zip(annots) {
        let page = dictionary! {
            "Type" => "Page", "Parent" => tree, "Annots" => annots,
            "Resources" => Dictionary::new(),
            "MediaBox" => vec![0.into(), 0.into(), 300.into(), 750.into()],
        };
        d.objects.insert(id, page.into());
    }
    d.objects.insert(
        tree,
        dictionary! { "Type" => "Pages", "Count" => 2, "Kids" => pages.map(Object::from).to_vec() }
            .into(),
    );
    let mut acroform = dictionary! {
        "Fields" => fields, "DR" => resources,
        "DA" => Object::string_literal(extra.form_appearance.unwrap_or("/Helv 12 Tf 0 g")),
    };
    if extra.xfa {
        acroform.set("XFA", Object::string_literal("<xdp/>"));
    }
    if extra.need_appearances {
        acroform.set("NeedAppearances", true);
    }
    let acroform = d.add_object(acroform);
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => tree, "AcroForm" => acroform };
    if extra.needs_rendering {
        catalog.set("NeedsRendering", true);
    }
    let catalog = d.add_object(catalog);
    d.trailer.set("Root", catalog);
    d.save(path).unwrap();
    path.to_path_buf()
}

/// Campos y lo que se les quiere poner.
type Asked<'a> = &'a [(&'a str, &'a [&'a str])];

fn fill(values: Asked<'_>) -> DocOp {
    DocOp::FillForm {
        values: values
            .iter()
            .map(|(id, v)| ((*id).to_owned(), v.iter().map(|&s| s.to_owned()).collect()))
            .collect(),
        flatten: false,
    }
}

fn fill_flat(values: &[(&str, &[&str])]) -> DocOp {
    match fill(values) {
        DocOp::FillForm { values, .. } => DocOp::FillForm {
            values,
            flatten: true,
        },
        other => other,
    }
}

fn fields(qpdf: &Qpdf, path: &Path, password: Option<&str>) -> BTreeMap<String, Field> {
    list_fields(qpdf, path, password, &ctx())
        .unwrap()
        .into_iter()
        .map(|f| (f.id.clone(), f))
        .collect()
}

fn values(fields: &BTreeMap<String, Field>, id: &str) -> Vec<String> {
    fields[id].value.clone()
}

/// Lo que enseña un recuadro de una página: su texto (sin espacios) y cuántos píxeles oscuros.
struct Shown {
    flat: PathBuf,
    _dir: tempfile::TempDir,
}

impl Shown {
    fn of(qpdf: &Qpdf, path: &Path) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let flat = dir.path().join("plano.pdf");
        let args = [
            "--flatten-annotations=screen",
            path.to_str().unwrap(),
            flat.to_str().unwrap(),
        ]
        .map(str::to_owned);
        qpdf.run(&args, &ctx()).unwrap();
        Self { flat, _dir: dir }
    }

    fn text(&self, page: i32, rect: Rect) -> String {
        let bytes = fs::read(&self.flat).unwrap();
        let library = Pdfium::default();
        let doc = library.load_pdf_from_byte_slice(&bytes, None).unwrap();
        let page = doc.pages().get(page).unwrap();
        let [x0, y0, x1, y1] = rect.map(|n| n as f32);
        let text = page.text().unwrap();
        text.inside_rect(PdfRect::new_from_values(y0, x0, y1, x1))
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    }

    fn ink(&self, rect: Rect) -> usize {
        // Página de 300 × 750 puntos dibujada a 300 de ancho: un píxel por punto.
        let image = pdfium()
            .open(&self.flat, None)
            .unwrap()
            .render_page(0, 300)
            .unwrap();
        let [x0, y0, x1, y1] = rect.map(|n| u32::try_from(n).unwrap());
        (x0..x1)
            .flat_map(|x| (750 - y1..750 - y0).map(move |y| (x, y)))
            .filter(|&(x, y)| image.get_pixel(x, y).0[0] < 160)
            .count()
    }
}

fn refusal(error: &SpError) -> &str {
    assert_eq!(error.code, ErrorCode::Unsupported, "{error:?}");
    assert!(error.user_detail);
    error.detail.as_deref().unwrap()
}

fn fixture(extra: &Extra) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = form(&dir.path().join("formulario.pdf"), extra);
    (dir, path)
}

#[test]
fn lists_the_visible_fields_with_what_they_hold() {
    let q = qpdf_or_skip!();
    let (_dir, path) = fixture(&Extra {
        previous: Some("José"),
        ..Extra::default()
    });

    let list = list_fields(&q, &path, None, &ctx()).unwrap();

    let ids: Vec<&str> = list.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "nombre",
            "notas",
            "corto",
            "fijo",
            "acepto",
            "color",
            "talla",
            "suelta",
            "pais",
            "otros",
            "libre",
            "repetido",
            "persona.ciudad",
            "doble",
            "estrecho"
        ]
    );
    assert!(list.iter().all(|f| f.page == 1));
    let fields = fields(&q, &path, None);
    assert_eq!(fields["nombre"].label, "Tu nombre");
    assert_eq!(values(&fields, "nombre"), ["José"]);
    assert_eq!(values(&fields, "fijo"), ["intocable"]);
    assert!(fields["fijo"].read_only);
    assert!(
        fields["notas"].kind
            == FieldKind::Text {
                multiline: true,
                max_len: None
            }
    );
    assert!(
        fields["corto"].kind
            == FieldKind::Text {
                multiline: false,
                max_len: Some(5)
            }
    );
    assert!(fields["acepto"].kind == FieldKind::Checkbox);
    assert!(values(&fields, "acepto").is_empty());
    assert!(
        fields["color"].kind
            == FieldKind::Radio {
                options: vec!["rojo".into(), "azul".into()]
            }
    );
    assert_eq!(values(&fields, "color"), ["rojo"]);
    assert!(
        fields["talla"].kind
            == FieldKind::Radio {
                options: vec!["pequeña".into(), "mediana".into()]
            }
    );
    assert!(
        fields["pais"].kind
            == FieldKind::Choice {
                options: vec!["es".into(), "co".into(), "mx".into()],
                labels: vec!["España".into(), "Colombia".into(), "México".into()],
                editable: false,
                multi: false,
            }
    );
    assert_eq!(values(&fields, "pais"), ["es"]);
    assert!(matches!(
        fields["otros"].kind,
        FieldKind::Choice { multi: true, .. }
    ));
    assert!(matches!(
        fields["libre"].kind,
        FieldKind::Choice { editable: true, .. }
    ));
    // Sin el contenido.
    assert!(!format!("{list:?}").contains("José"));
}

#[test]
fn fills_every_kind_and_shows_each_value() {
    let q = qpdf_or_skip!();
    let (_dir, path) = fixture(&Extra {
        previous: Some("Previo"),
        ..Extra::default()
    });
    let op = fill(&[
        ("nombre", &["Núñez ¿Ángel? €“ok”"]),
        ("notas", &["primera línea\r\nsegunda línea\ntercera"]),
        ("corto", &["ñandú"]),
        ("acepto", &["on"]),
        ("color", &["azul"]),
        ("talla", &["mediana"]),
        ("suelta", &["on"]),
        ("pais", &["co"]),
        ("otros", &["opción28", "opción27"]),
        ("libre", &["Otro país: Perú"]),
        ("repetido", &["dos veces"]),
        ("persona.ciudad", &["Bogotá"]),
        ("doble", &["igual"]),
    ]);

    let outcome = exec(&q, &op, &path, None).unwrap();

    let out = output(&outcome);
    assert_eq!(name(out), "formulario-rellenado.pdf");
    assert!(outcome.notices.is_empty(), "{:?}", outcome.notices);
    assert!(!format!("{op:?}").contains("Bogot"));
    let read = fields(&q, out, None);
    for (id, expected) in [
        ("nombre", vec!["Núñez ¿Ángel? €“ok”"]),
        ("notas", vec!["primera línea\nsegunda línea\ntercera"]),
        ("corto", vec!["ñandú"]),
        ("acepto", vec!["on"]),
        ("color", vec!["azul"]),
        ("talla", vec!["mediana"]),
        ("suelta", vec!["on"]),
        ("pais", vec!["co"]),
        ("otros", vec!["opción27", "opción28"]),
        ("libre", vec!["Otro país: Perú"]),
        ("repetido", vec!["dos veces"]),
        ("persona.ciudad", vec!["Bogotá"]),
        ("doble", vec!["igual"]),
        ("fijo", vec!["intocable"]),
    ] {
        assert_eq!(values(&read, id), expected, "{id}");
    }
    let shown = Shown::of(&q, out);
    assert_eq!(shown.text(0, NOMBRE), "Núñez¿Ángel?€“ok”");
    assert_eq!(shown.text(0, NOTAS), "primeralíneasegundalíneatercera");
    assert_eq!(shown.text(0, CORTO), "ñandú");
    assert_eq!(shown.text(0, FIJO), "intocable");
    assert_eq!(shown.text(0, PAIS), "Colombia");
    assert_eq!(shown.text(0, LIBRE), "Otropaís:Perú");
    assert_eq!(shown.text(0, CIUDAD), "Bogotá");
    assert_eq!(shown.text(0, DOBLE_A), "igual");
    assert_eq!(shown.text(0, DOBLE_B), "igual");
    assert_eq!(shown.text(0, REPETIDO), "dosveces");
    assert_eq!(shown.text(1, REPETIDO), "dosveces");
    // La lista se desplaza hasta lo elegido.
    let list = shown.text(0, OTROS);
    assert!(
        list.contains("opción27") && list.contains("opción28"),
        "{list}"
    );
    // Marcas: la elegida está rellena y las demás no.
    let marked = |rect| shown.ink(rect) > 150;
    assert!(marked(ACEPTO));
    assert!(marked(AZUL) && !marked(ROJO));
    assert!(marked(TALLA_M) && !marked(TALLA_S));
    assert!(shown.ink(SIN_DIBUJO) > 10);
}

/// Los casos en los que la comprobación no debe dar por perdido lo que sí se ve.
#[test]
#[cfg_attr(
    target_os = "macos",
    ignore = "PDFium de macOS no devuelve el texto de un campo girado 180° (MK/R) en una página girada: la comprobación de lo dibujado lo da por perdido; pendiente de investigar"
)]
fn accepts_what_is_visible_in_unusual_layouts() {
    let q = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let path = form(&dir.path().join("formulario.pdf"), &Extra::default());
    let mut doc = Document::load(&path).unwrap();
    for object in doc.objects.values_mut() {
        let Ok(dict) = object.as_dict_mut() else {
            continue;
        };
        let named = |d: &Dictionary, n: &str| {
            d.get(b"T")
                .and_then(Object::as_str)
                .is_ok_and(|t| t == n.as_bytes())
        };
        // Casillas separadas, letra automática, a la derecha y girado; y una página girada.
        if named(dict, "corto") {
            dict.set("Ff", 1 << 24);
        } else if named(dict, "libre") {
            dict.set("Ff", 0);
            dict.set("FT", "Tx");
            dict.set("DA", Object::string_literal("/Helv 0 Tf 0 g"));
        } else if named(dict, "estrecho") {
            dict.set("Q", 2);
        } else if named(dict, "nombre") {
            dict.set("MK", dictionary! { "R" => 180 });
        }
        if dict
            .get(b"Type")
            .and_then(Object::as_name)
            .is_ok_and(|t| t == b"Page")
        {
            dict.set("Rotate", 90);
        }
    }
    doc.save(&path).unwrap();
    let op = fill(&[
        ("corto", &["ABC12"]),
        (
            "libre",
            &["un texto largo que se encoge hasta caber en una sola línea"],
        ),
        ("estrecho", &["sí"]),
        ("nombre", &["ﬁn ½ ² º ª ™ … – — µ"]),
        (
            "notas",
            &[
                "palabras que dan para más de una línea del recuadro, bien-intencionadas y-con-guiones",
            ],
        ),
    ]);

    let outcome = exec(&q, &op, &path, None).unwrap();

    assert!(
        outcome
            .notices
            .iter()
            .all(|n| n.contains("fuentes de este equipo")),
        "{:?}",
        outcome.notices
    );
    exec(&q, &fill(&[("nombre", &["日本語 مرحبا"])]), &path, None)
        .map(|o| {
            assert!(
                o.notices.iter().any(|n| n.contains("sin unir")),
                "{:?}",
                o.notices
            );
            assert!(o.notices.iter().any(|n| n.contains("de este equipo")));
        })
        .unwrap();
}

#[test]
fn clears_fields_and_leaves_the_rest_alone() {
    let q = qpdf_or_skip!();
    let (_dir, path) = fixture(&Extra {
        previous: Some("Previo"),
        ..Extra::default()
    });

    let first = exec(&q, &fill(&[("acepto", &["on"])]), &path, None).unwrap();
    assert_eq!(
        values(&fields(&q, output(&first), None), "nombre"),
        ["Previo"]
    );

    let op = fill(&[
        ("acepto", &[]),
        ("color", &[]),
        ("nombre", &[""]),
        ("pais", &[]),
    ]);
    let outcome = exec(&q, &op, output(&first), None).unwrap();

    let read = fields(&q, output(&outcome), None);
    for id in ["acepto", "color", "nombre", "pais"] {
        assert!(values(&read, id).is_empty(), "{id}");
    }
    let shown = Shown::of(&q, output(&outcome));
    assert_eq!(shown.text(0, NOMBRE), "");
    assert_eq!(shown.text(0, PAIS), "");
    assert!(shown.ink(ROJO) < 150 && shown.ink(ACEPTO) < 150);
}

#[test]
fn refuses_what_would_not_be_written_as_asked() {
    let q = qpdf_or_skip!();
    let (_dir, path) = fixture(&Extra::default());
    let refused: [(Asked<'_>, &str); 12] = [
        (&[("no-existe", &["secreto"])], "no tiene uno de los campos"),
        (&[("oculto", &["secreto"])], "no tiene uno de los campos"),
        (&[("fijo", &["secreto"])], "solo lectura"),
        (&[("corto", &["secreto"])], "como mucho 5"),
        (&[("nombre", &["secreto\nsecreto"])], "una sola línea"),
        (&[("nombre", &["secreto\u{1}"])], "no se pueden escribir"),
        (&[("pais", &["secreto"])], "no tiene esa opción"),
        (&[("color", &["secreto"])], "no tiene esa opción"),
        (&[("acepto", &["secreto"])], "no tiene esa opción"),
        (&[("otros", &["opción1", "secreto"])], "no tiene esa opción"),
        (&[("nombre", &["secreto", "dos"])], "un solo valor"),
        (&[], "No has cambiado"),
    ];

    for (asked, why) in refused {
        let error = exec(&q, &fill(asked), &path, None).unwrap_err();
        assert!(refusal(&error).contains(why), "{why}: {error:?}");
        assert!(
            !format!("{error:?}{error}").contains("secreto"),
            "{error:?}"
        );
    }
}

#[test]
fn refuses_characters_that_cannot_be_drawn() {
    let q = qpdf_or_skip!();
    let (_dir, path) = fixture(&Extra::default());

    // Emoji, uso privado y devanagari: PDFium los omite sin avisar.
    for (id, value) in [
        ("nombre", "hola 😀"),
        ("notas", "a\u{e000}b"),
        ("libre", "नमस्ते"),
        ("repetido", "x\u{10fffd}"),
    ] {
        let error = exec(&q, &fill(&[(id, &[value])]), &path, None).unwrap_err();
        assert!(
            refusal(&error).contains("no se pueden dibujar"),
            "{error:?}"
        );
        assert!(!format!("{error:?}").contains(value), "{error:?}");
    }
}

/// Una fuente del sistema con la tabla `loca` a cero: todos sus glifos quedan vacíos.
fn hollow_font() -> Option<Vec<u8>> {
    let mut font = fs::read(r"C:\Windows\Fonts\arial.ttf").ok()?;
    let word = |f: &[u8], at: usize| u32::from_be_bytes(f[at..at + 4].try_into().unwrap()) as usize;
    let tables = u16::from_be_bytes([font[4], font[5]]) as usize;
    let at = (0..tables)
        .map(|i| 12 + 16 * i)
        .find(|&at| &font[at..at + 4] == b"loca")?;
    let (start, length) = (word(&font, at + 8), word(&font, at + 12));
    font[start..start + length].fill(0);
    Some(font)
}

#[test]
fn refuses_a_field_font_without_the_drawings() {
    let q = qpdf_or_skip!();
    let Some(font) = hollow_font() else {
        eprintln!("SKIP: sin arial.ttf");
        return;
    };
    let (_dir, path) = fixture(&Extra {
        blank_font: Some(font),
        ..Extra::default()
    });

    let error = exec(&q, &fill(&[("nombre", &["texto"])]), &path, None).unwrap_err();

    assert!(refusal(&error).contains("«Tu nombre»"), "{error:?}");
}

#[test]
fn text_that_does_not_fit_is_told_or_refused() {
    let q = qpdf_or_skip!();
    let (_dir, path) = fixture(&Extra::default());
    let long = "una frase bastante más larga que el recuadro";

    let error = exec(&q, &fill_flat(&[("estrecho", &[long])]), &path, None).unwrap_err();
    assert!(refusal(&error).contains("no cabe"), "{error:?}");
    assert!(!format!("{error:?}").contains("frase"));

    let outcome = exec(&q, &fill(&[("estrecho", &[long])]), &path, None).unwrap();
    assert_eq!(
        values(&fields(&q, output(&outcome), None), "estrecho"),
        [long]
    );
    assert!(outcome.notices.iter().any(|n| n.contains("«estrecho»")));
    let shown = Shown::of(&q, output(&outcome)).text(0, ESTRECHO);
    assert!(
        shown.contains("una") && !shown.contains("recuadro"),
        "{shown}"
    );
}

#[test]
fn flatten_leaves_the_values_on_the_page_and_no_fields() {
    let q = qpdf_or_skip!();
    let (_dir, path) = fixture(&Extra::default());
    let op = fill_flat(&[
        ("nombre", &["Íñigo"]),
        ("color", &["azul"]),
        ("pais", &["mx"]),
    ]);

    let outcome = exec(&q, &op, &path, None).unwrap();

    let out = output(&outcome);
    assert!(list_fields(&q, out, None, &ctx()).unwrap().is_empty());
    let page = common::read(out, None).text[0].clone();
    assert!(page.contains("Íñigo") && page.contains("México"), "{page}");
    let shown = Shown::of(&q, out);
    assert!(shown.ink(AZUL) > 150 && shown.ink(ROJO) < 150);
}

#[test]
fn keeps_the_protection_and_asks_for_the_password() {
    let q = qpdf_or_skip!();
    let (_dir, plain) = fixture(&Extra::default());
    let path = encrypt(&q, &plain, "cifrado.pdf", "abre", "dueño", &[]);

    let error = list_fields(&q, &path, None, &ctx()).unwrap_err();
    assert_eq!(error.code, ErrorCode::Password);
    let op = fill(&[("nombre", &["Ana"])]);
    assert_eq!(
        exec(&q, &op, &path, None).unwrap_err().code,
        ErrorCode::Password
    );
    assert_eq!(fields(&q, &path, Some("abre")).len(), 15);

    let outcome = exec(&q, &op, &path, Some("abre")).unwrap();

    let out = output(&outcome);
    assert!(try_read(out, None).is_none());
    assert_eq!(values(&fields(&q, out, Some("abre")), "nombre"), ["Ana"]);
    let flat = exec(&q, &fill_flat(&[("nombre", &["Eva"])]), &path, Some("abre"));
    let flat = flat.unwrap();
    assert!(try_read(output(&flat), None).is_none());
    assert!(common::read(output(&flat), Some("abre")).text[0].contains("Eva"));
}

#[test]
fn signed_documents_are_warned_and_formless_ones_refused() {
    let q = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let signed = write(
        &dir.path().join("firmado.pdf"),
        &common::Spec {
            signed: true,
            field: Some(common::Field {
                value: "",
                need_appearances: false,
                drawn: None,
            }),
            ..spec(1)
        },
    );

    let outcome = exec(&q, &fill(&[("nombre", &["Ana"])]), &signed, None).unwrap();
    assert!(
        outcome.notices[0].contains("firma"),
        "{:?}",
        outcome.notices
    );

    let bare = write(&dir.path().join("sin.pdf"), &spec(1));
    assert!(list_fields(&q, &bare, None, &ctx()).unwrap().is_empty());
    let error = exec(&q, &fill(&[("nombre", &["Ana"])]), &bare, None).unwrap_err();
    assert!(refusal(&error).contains("no tiene campos"));
}

#[test]
fn xfa_is_removed_or_refused() {
    let q = qpdf_or_skip!();
    let (_dir, hybrid) = fixture(&Extra {
        xfa: true,
        ..Extra::default()
    });
    let outcome = exec(&q, &fill(&[("nombre", &["Ana"])]), &hybrid, None).unwrap();
    assert!(outcome.notices.iter().any(|n| n.contains("XFA")));
    let bytes = fs::read(output(&outcome)).unwrap();
    let doc = Document::load_mem(&bytes).unwrap();
    assert!(doc.objects.values().all(|o| {
        o.as_dict().map_or(true, |d| {
            d.get(b"XFA").is_err() && d.get(b"NeedAppearances").is_err()
        })
    }));

    let (_dir, dynamic) = fixture(&Extra {
        xfa: true,
        needs_rendering: true,
        ..Extra::default()
    });
    let error = list_fields(&q, &dynamic, None, &ctx()).unwrap_err();
    assert!(refusal(&error).contains("XFA"));
    let error = exec(&q, &fill(&[("nombre", &["Ana"])]), &dynamic, None).unwrap_err();
    assert!(refusal(&error).contains("XFA"));
}

#[test]
fn tells_when_a_redrawn_previous_value_is_lost() {
    let q = qpdf_or_skip!();
    let (_dir, path) = fixture(&Extra {
        need_appearances: true,
        previous: Some("sonrisa 😀"),
        ..Extra::default()
    });

    let outcome = exec(&q, &fill(&[("corto", &["hola"])]), &path, None).unwrap();

    assert!(
        outcome.notices.iter().any(|n| n.contains("«Tu nombre»")),
        "{:?}",
        outcome.notices
    );
    let read = fields(&q, output(&outcome), None);
    assert_eq!(values(&read, "nombre"), ["sonrisa 😀"]);
    assert_eq!(Shown::of(&q, output(&outcome)).text(0, CORTO), "hola");
}

#[test]
fn cancelled_leaves_nothing() {
    let q = qpdf_or_skip!();
    let (_dir, path) = fixture(&Extra::default());
    let cancel = CancelToken::new();
    cancel.cancel();

    let error = exec_with(
        &q,
        &fill(&[("nombre", &["Ana"])]),
        &path,
        None,
        &JobCtx::for_test(cancel),
    )
    .unwrap_err();

    assert_eq!(error.code, ErrorCode::Cancelled);
}

const LONG: &str = "una frase bastante más larga que el recuadro";

#[test]
fn flatten_refuses_an_untouched_value_it_cannot_draw() {
    let q = qpdf_or_skip!();
    for need_appearances in [false, true] {
        let (_dir, path) = fixture(&Extra {
            need_appearances,
            previous: Some("sonrisa 😀"),
            ..Extra::default()
        });

        let error = exec(&q, &fill_flat(&[("corto", &["hola"])]), &path, None).unwrap_err();

        assert!(refusal(&error).contains("«Tu nombre»"), "{error:?}");
        assert!(!format!("{error:?}").contains("sonrisa"));
    }
}

#[test]
fn an_untouched_value_already_cut_on_screen_is_told() {
    let q = qpdf_or_skip!();
    for (need_appearances, flat) in [(false, true), (true, true), (true, false)] {
        let (_dir, path) = fixture(&Extra {
            need_appearances,
            narrow: Some(LONG),
            ..Extra::default()
        });
        let asked: Asked<'_> = &[("corto", &["hola"])];
        let op = if flat { fill_flat(asked) } else { fill(asked) };

        let outcome = exec(&q, &op, &path, None).unwrap();

        assert!(
            outcome.notices.iter().any(|n| n.contains("«estrecho»")),
            "{need_appearances} {flat}: {:?}",
            outcome.notices
        );
        assert!(!format!("{:?}", outcome.notices).contains("frase"));
    }
}

/// Una apariencia propia que no enseña el valor: aplanando se pierde, y se dice.
#[test]
fn flatten_tells_a_stale_appearance() {
    let q = qpdf_or_skip!();
    let dir = tempfile::tempdir().unwrap();
    let stale = write(
        &dir.path().join("viejo.pdf"),
        &common::Spec {
            field: Some(common::Field {
                value: "escondido",
                need_appearances: false,
                drawn: Some("otra cosa"),
            }),
            ..spec(1)
        },
    );

    let outcome = exec(&q, &fill_flat(&[]), &stale, None).unwrap();

    assert!(
        outcome.notices.iter().any(|n| n.contains("«nombre»")),
        "{:?}",
        outcome.notices
    );
}

#[test]
fn the_form_default_appearance_is_the_one_checked() {
    let q = qpdf_or_skip!();
    let mut cases = vec![Extra {
        form_appearance: Some("/ZaDb 12 Tf 0 g"),
        ..Extra::default()
    }];
    cases.extend(hollow_font().map(|font| Extra {
        blank_font: Some(font),
        form_appearance: Some("/Hueca 12 Tf 0 g"),
        ..Extra::default()
    }));
    for extra in cases {
        let (_dir, path) = fixture(&extra);

        let error = exec(&q, &fill(&[("nombre", &["texto"])]), &path, None).unwrap_err();

        assert!(
            refusal(&error).contains("no se pueden dibujar"),
            "{error:?}"
        );
    }
}

/// Cambia el diccionario de cada campo con nombre y guarda.
fn edit_fields(path: &Path, mut change: impl FnMut(&str, &mut Dictionary)) {
    let mut doc = Document::load(path).unwrap();
    for object in doc.objects.values_mut() {
        let Ok(dict) = object.as_dict_mut() else {
            continue;
        };
        let Ok(name) = dict.get(b"T").and_then(Object::as_str) else {
            continue;
        };
        let name = String::from_utf8_lossy(name).into_owned();
        change(&name, dict);
    }
    doc.save(path).unwrap();
}

#[test]
fn a_blank_option_can_be_chosen_and_cleared() {
    let q = qpdf_or_skip!();
    let (_dir, path) = fixture(&Extra::default());
    edit_fields(&path, |name, dict| {
        if ["pais", "libre", "otros"].contains(&name) {
            let options: Vec<Object> = [("", "(ninguno)"), ("es", "España")]
                .iter()
                .map(|(v, l)| Object::Array(vec![utf16(v), utf16(l)]))
                .collect();
            dict.set("Opt", options);
            dict.set("V", utf16("es"));
            dict.set("DV", utf16("es"));
            dict.remove(b"I");
        }
    });

    let cleared = fill(&[("pais", &[]), ("libre", &[]), ("otros", &[])]);
    let outcome = exec(&q, &cleared, &path, None).unwrap();
    let read = fields(&q, output(&outcome), None);
    // En una lista de una sola, no elegir nada es la opción en blanco.
    assert_eq!(values(&read, "pais"), [""]);
    assert_eq!(values(&read, "libre"), [""]);
    assert!(values(&read, "otros").is_empty());
    let shown = Shown::of(&q, output(&outcome));
    assert_eq!(shown.text(0, PAIS), "(ninguno)");
    assert_eq!(shown.text(0, LIBRE), "(ninguno)");

    let blank = fill(&[("pais", &[""]), ("libre", &[""]), ("otros", &[""])]);
    let outcome = exec(&q, &blank, &path, None).unwrap();
    let read = fields(&q, output(&outcome), None);
    for id in ["pais", "libre", "otros"] {
        assert_eq!(values(&read, id), [""], "{id}");
    }
    assert_eq!(Shown::of(&q, output(&outcome)).text(0, PAIS), "(ninguno)");
}

#[test]
fn repeated_names_that_disagree_are_read_only() {
    let q = qpdf_or_skip!();
    for (key, value) in [("Ff", 1 << 12), ("MaxLen", 3)] {
        let (_dir, path) = fixture(&Extra::default());
        let mut first = true;
        edit_fields(&path, |name, dict| {
            if name == "doble" && std::mem::take(&mut first) {
                dict.set(key, value);
            }
        });

        assert!(fields(&q, &path, None)["doble"].read_only, "{key}");
    }
    // Opciones distintas: el índice elegido no valdría para las dos.
    let (_dir, path) = fixture(&Extra::default());
    edit_fields(&path, |name, dict| {
        if name == "libre" {
            dict.set("Opt", vec![utf16("co"), utf16("es")]);
        }
        if name == "pais" || name == "libre" {
            dict.set("T", Object::string_literal("lugar"));
            dict.set("Ff", 1 << 17);
        }
    });
    assert!(fields(&q, &path, None)["lugar"].read_only);
    let error = exec(&q, &fill(&[("lugar", &["co"])]), &path, None).unwrap_err();
    assert!(refusal(&error).contains("solo lectura"));
}

#[test]
fn keeps_attachments_bookmarks_links_and_layers() {
    let q = qpdf_or_skip!();
    let (_dir, path) = fixture(&Extra::default());
    let mut doc = Document::load(&path).unwrap();
    let page = *doc.get_pages().get(&1).unwrap();
    let outlines = doc.new_object_id();
    let item = doc.add_object(dictionary! {
        "Title" => Object::string_literal("Capitulo"), "Parent" => outlines,
        "Dest" => vec![page.into(), "Fit".into()],
    });
    doc.objects.insert(
        outlines,
        dictionary! { "Type" => "Outlines", "First" => item, "Last" => item, "Count" => 1 }.into(),
    );
    let data = doc.add_object(Stream::new(
        dictionary! { "Type" => "EmbeddedFile" },
        b"contenido-adjunto".to_vec(),
    ));
    let file = doc.add_object(dictionary! {
        "Type" => "Filespec", "F" => Object::string_literal("nota.txt"),
        "EF" => dictionary! { "F" => data },
    });
    let layer =
        doc.add_object(dictionary! { "Type" => "OCG", "Name" => Object::string_literal("Capa") });
    let link = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Link",
        "Rect" => vec![20.into(), 20.into(), 120.into(), 40.into()],
        "A" => dictionary! {
            "S" => "URI", "URI" => Object::string_literal("https://example.invalid/x"),
        },
    });
    let annots = doc
        .get_dictionary_mut(page)
        .unwrap()
        .get_mut(b"Annots")
        .unwrap();
    annots.as_array_mut().unwrap().push(link.into());
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = doc.get_dictionary_mut(root).unwrap();
    catalog.set("Outlines", outlines);
    catalog.set(
        "Names",
        dictionary! { "EmbeddedFiles" => dictionary! {
            "Names" => vec![Object::string_literal("nota.txt"), file.into()],
        } },
    );
    catalog.set(
        "OCProperties",
        dictionary! { "OCGs" => vec![layer.into()], "D" => Dictionary::new() },
    );
    doc.save(&path).unwrap();

    for op in [
        fill(&[("nombre", &["Ana"])]),
        fill_flat(&[("nombre", &["Ana"])]),
    ] {
        let outcome = exec(&q, &op, &path, None).unwrap();
        let out = output(&outcome);

        let doc = Document::load(out).unwrap();
        let first = *doc.get_pages().get(&1).unwrap();
        let links = doc
            .get_page_annotations(first)
            .unwrap()
            .into_iter()
            .filter(|a| {
                a.get(b"Subtype")
                    .and_then(Object::as_name)
                    .is_ok_and(|t| t == b"Link")
                    && a.get(b"A").is_ok()
            })
            .count();
        assert_eq!(links, 1);
        let catalog = doc.catalog().unwrap();
        for key in [&b"Outlines"[..], b"Names", b"OCProperties"] {
            assert!(catalog.get(key).is_ok());
        }
        let has = |test: &dyn Fn(&Dictionary) -> bool| {
            doc.objects.values().any(|o| match o {
                Object::Stream(s) => test(&s.dict),
                o => o.as_dict().is_ok_and(test),
            })
        };
        let typed = |d: &Dictionary, kind: &[u8]| {
            d.get(b"Type")
                .and_then(Object::as_name)
                .is_ok_and(|t| t == kind)
        };
        assert!(has(&|d| typed(d, b"EmbeddedFile")));
        assert!(has(&|d| typed(d, b"OCG")));
        assert!(has(&|d| d
            .get(b"Title")
            .and_then(Object::as_str)
            .is_ok_and(|t| t == b"Capitulo")));
    }
}
