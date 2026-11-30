//! La apariencia del campo de firma: un formulario con el nombre del firmante y la fecha (y, si
//! se eligió, la imagen de firma), colocado como en el visor y derecho aunque la página esté
//! girada.
//!
//! Se construye en un documento lopdf aparte con lo que exige PDF/A-2b: la fuente incrustada
//! (Helvetica → Arial del equipo, mismas medidas, en subconjunto), el texto en gris de
//! dispositivo y las imágenes sin `/Interpolate`. Si el original dice cumplir PDF/A, el borde, el
//! relleno y la imagen van en el espacio de su perfil de salida (RGB, CMYK o gris) y, en PDF/A-1,
//! sin transparencia (la imagen se aplana sobre blanco) y con la codificación WinAnsi sin
//! `/Differences` que pide para las TrueType.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use lopdf::{Dictionary, Object, ObjectId, Stream, dictionary};
use sp_core::{ErrorCode, SpError, SpResult};

use crate::annotate::matrix;
use crate::elements::{Box2, Rgb};
use crate::overlay::{Overlay, Rect, View};
use crate::pdfa::fonts::{self, Library};
use crate::picture::{self, Colors, Picture};
use crate::winansi;

/// Lo que se ve dentro del recuadro.
pub(crate) enum Look {
    /// La imagen de firma a la izquierda y el texto a su derecha.
    Picture(Picture),
    /// Solo texto, con borde y relleno opcionales.
    Plain {
        stroke: Option<Rgb>,
        fill: Option<Rgb>,
        width: f32,
    },
}

/// Lo que admite el documento que se firma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Palette {
    /// El espacio de color de dispositivo del borde, el relleno y la imagen.
    pub colors: Colors,
    /// PDF/A-1: sin transparencia ni `/Differences` en la fuente.
    pub pdfa1: bool,
}

impl Palette {
    /// Un documento que no dice cumplir PDF/A.
    pub const ANY: Self = Self {
        colors: Colors::Rgb,
        pdfa1: false,
    };
}

/// La apariencia, lista para numerar: sus objetos y cuál es el formulario.
pub(crate) struct Built {
    pub doc: lopdf::Document,
    pub form: ObjectId,
}

/// Tamaño mínimo del texto que se acepta, en puntos.
const MIN_FONT: f32 = 3.0;
const MAX_FONT: f32 = 16.0;
/// Línea base e interlineado, en veces el tamaño (como Editar).
const BASELINE: f32 = 0.93;
const LEADING: f32 = 1.2;
/// Tamaño de la primera y la última línea respecto al nombre.
const SMALL: f32 = 0.72;

fn refuse(why: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

fn too_small() -> SpError {
    refuse(
        "El recuadro de la firma es demasiado pequeño para el nombre y la fecha: hazlo más grande.",
    )
}

/// `stroke`: el color del borde (`RG`, `K`, `G`); si no, el del relleno.
fn set_color(out: &mut String, Rgb(r, g, b): Rgb, colors: Colors, stroke: bool) {
    for v in colors.convert([r, g, b]) {
        let _ = write!(out, "{v:.4} ");
    }
    let operator = match colors {
        Colors::Rgb => "rg",
        Colors::Cmyk => "k",
        Colors::Gray => "g",
    };
    if stroke {
        out.push_str(&operator.to_ascii_uppercase());
    } else {
        out.push_str(operator);
    }
    out.push(' ');
}

/// La apariencia vacía de una firma invisible.
pub(crate) fn empty() -> Built {
    let mut doc = lopdf::Document::with_version("1.7");
    let form = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 0.into(), 0.into()],
            "Resources" => Dictionary::new(),
        },
        Vec::new(),
    ));
    Built { doc, form }
}

/// Las líneas que se escriben, ya codificadas.
fn lines(name: &str, when: &str) -> SpResult<[Vec<u8>; 3]> {
    let encode = |text: &str| winansi::encode(text);
    let name = encode(name).map_err(|bad| {
        refuse(format!(
            "El nombre del certificado tiene caracteres que no se pueden dibujar en el recuadro ({}): firma sin recuadro visible.",
            winansi::describe(&bad)
        ))
    })?;
    let fixed = |text: &str| encode(text).map_err(|_| too_small());
    Ok([fixed("Firmado digitalmente por")?, name, fixed(when)?])
}

/// El formulario del recuadro `at` (coordenadas del visor) de una página vista como `view`, cuyo
/// `/Rect` en la página es `rect`.
///
/// # Errors
/// `Unsupported` si el texto no cabe o el nombre no se puede dibujar, o si falta la fuente del
/// equipo.
pub(crate) fn build(
    view: &View,
    rect: Rect,
    at: Box2,
    look: Look,
    (name, when): (&str, &str),
    palette: Palette,
) -> SpResult<Built> {
    let text = lines(name, when)?;
    let Box2 { x, y, w, h } = at;
    let pad = (w.min(h) * 0.08).max(1.0);
    let [a, b, c, d, e, f] = matrix(view);
    let mut content = format!("{a} {b} {c} {d} {e:.4} {f:.4} cm\n");
    let mut overlay = Overlay::new();
    let mut resources = Dictionary::new();

    // Fondo, borde e imagen.
    let mut text_x = x + pad;
    match look {
        Look::Plain {
            stroke,
            fill,
            width,
        } => {
            content.push_str("q ");
            let operator = match (stroke, fill) {
                (Some(_), Some(_)) => "B",
                (Some(_), None) => "S",
                (None, Some(_)) => "f",
                (None, None) => "n",
            };
            if let Some(fill) = fill {
                set_color(&mut content, fill, palette.colors, false);
            }
            if let Some(stroke) = stroke {
                set_color(&mut content, stroke, palette.colors, true);
                let _ = write!(content, "{width:.4} w ");
            }
            let half = if stroke.is_some() { width / 2.0 } else { 0.0 };
            let _ = writeln!(
                content,
                "{:.4} {:.4} {:.4} {:.4} re {operator} Q",
                x + half,
                y + half,
                (w - 2.0 * half).max(0.0),
                (h - 2.0 * half).max(0.0)
            );
        }
        Look::Picture(loaded) => {
            let loaded = picture::adapt(loaded, palette.colors, palette.pdfa1)?;
            let (pw, ph) = (loaded.width as f32, loaded.height as f32);
            let room = (h - 2.0 * pad).max(1.0);
            let image_w = (w * 0.45 - pad).min(room * pw / ph).max(1.0);
            let image_h = image_w * ph / pw;
            let top = y + (h - image_h) / 2.0;
            let image = picture::add(&mut overlay, loaded);
            resources.set("XObject", dictionary! { "Im0" => image });
            let _ = writeln!(
                content,
                "q {image_w:.4} 0 0 {:.4} {:.4} {:.4} cm /Im0 Do Q",
                -image_h,
                x + pad,
                top + image_h
            );
            text_x = x + pad + image_w + pad;
        }
    }

    // El texto: lo que quepa a lo ancho y a lo alto, centrado en vertical.
    let room_w = x + w - pad - text_x;
    let room_h = h - 2.0 * pad;
    let scales = [SMALL, 1.0, SMALL];
    let total: f32 = scales.iter().sum::<f32>() * LEADING;
    let mut size = (room_h / total).min(MAX_FONT);
    for (line, scale) in text.iter().zip(scales) {
        let needed = winansi::width(line, scale);
        if needed > 0.0 {
            size = size.min(room_w / needed);
        }
    }
    if size.is_nan() || size < MIN_FONT {
        return Err(too_small());
    }
    let mut baseline = y + (h - total * size) / 2.0;
    content.push_str("q 0 g BT ");
    for (line, scale) in text.iter().zip(scales) {
        let line_size = size * scale;
        let _ = write!(
            content,
            "/F0 {line_size:.4} Tf 1 0 0 -1 {text_x:.4} {:.4} Tm {} Tj ",
            baseline + BASELINE * line_size,
            winansi::hex_string(line)
        );
        baseline += LEADING * line_size;
    }
    content.push_str("ET Q\n");

    // La fuente, incrustada solo con los glifos de los códigos usados: los demás códigos se
    // declaran `.notdef`, así el subconjunto no lleva las 224 letras de WinAnsi.
    let mut doc = overlay.doc;
    let used: BTreeSet<u8> = text.iter().flatten().copied().collect();
    let mut differences: Vec<Object> = Vec::new();
    for code in (0..=255_u8).filter(|c| !used.contains(c)) {
        differences.push(i64::from(code).into());
        differences.push(Object::Name(b".notdef".to_vec()));
    }
    let mut font_dict = winansi::font();
    if !palette.pdfa1 {
        font_dict.set(
            "Encoding",
            dictionary! {
                "Type" => "Encoding",
                "BaseEncoding" => "WinAnsiEncoding",
                "Differences" => differences,
            },
        );
    }
    let font = doc.add_object(font_dict);
    fonts::embed(&mut doc, &Library::system(), font, &used).map_err(|_| {
        refuse("No se encontró en el equipo la fuente con que dibujar el recuadro de la firma (Arial): firma sin recuadro visible.")
    })?;
    resources.set("Font", dictionary! { "F0" => font });
    // PDF/A-2b no admite `/Interpolate`; lo que no va comprimido (el programa de la fuente) se
    // comprime.
    for object in doc.objects.values_mut() {
        if let Object::Stream(stream) = object {
            stream.dict.remove(b"Interpolate");
            if stream.dict.get(b"Filter").is_err() {
                stream.content = deflate(&stream.content)?;
                stream.dict.set("Filter", "FlateDecode");
            }
        }
    }
    let form = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => rect.iter().map(|&v| Object::Real(v as f32)).collect::<Vec<_>>(),
            "Resources" => resources,
        },
        content.into_bytes(),
    ));
    Ok(Built { doc, form })
}

fn deflate(data: &[u8]) -> SpResult<Vec<u8>> {
    use std::io::Write as _;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(data)?;
    Ok(encoder.finish()?)
}
