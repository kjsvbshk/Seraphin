//! Recomprimir las imágenes de un PDF ya cargado. Solo las que se entienden por completo: 8 bits,
//! gris o RGB (también por perfil ICC), JPEG o Flate, sin máscara de color, recorte ni `Decode`.
//! Ante cualquier duda (también sobre a qué tamaño se ve), la imagen se queda como estaba.

use std::collections::HashSet;
use std::io::Cursor;

use image::codecs::jpeg::{JpegDecoder, JpegEncoder};
use image::imageops::FilterType;
use image::{DynamicImage, ExtendedColorType, GrayImage, ImageEncoder, RgbImage};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use sp_core::{JobCtx, SpResult};

use crate::op::Level;
use crate::usage::{self, Use};

/// Lado mínimo: las imágenes diminutas suelen estirarse (degradados, tramas).
const MIN_SIDE: u32 = 16;
/// Por debajo de este peso no hay nada que ganar.
const MIN_BYTES: usize = 2048;
/// Píxeles que se llegan a decodificar de una imagen: reducirla usa unos 21 bytes por píxel.
const MAX_PIXELS: u64 = 16_000_000;
/// Tope de un perfil ICC descomprimido.
const MAX_PROFILE: usize = 16 << 20;
/// Puntos por pulgada por debajo de los cuales una imagen se ve ampliada, y con ella los defectos
/// de JPEG.
const MIN_PPP: f64 = 72.0;
/// Reducir menos que esto no compensa volver a muestrear.
const MAX_SCALE: f64 = 0.9;

struct Candidate {
    width: u32,
    height: u32,
    /// 1 (gris) o 3 (RGB).
    channels: u8,
    jpeg: bool,
    /// Tiene máscara suave: no se le cambian las dimensiones.
    soft_mask: bool,
}

impl Candidate {
    fn too_large(&self) -> bool {
        u64::from(self.width) * u64::from(self.height) > MAX_PIXELS
    }
}

/// Puntos por pulgada y calidad JPEG.
fn settings(level: Level) -> (f64, u8) {
    match level {
        Level::Normal => (180.0, 78),
        Level::Strong => (110.0, 55),
    }
}

/// Lo que ha pasado con las imágenes.
#[derive(Debug)]
pub(crate) struct Recompressed {
    /// Cuántas se han sustituido.
    pub replaced: usize,
    /// Alguna se podría haber recomprimido, pero no se sabe a qué tamaño se ve.
    pub unmeasured: bool,
    /// Alguna se podría haber recomprimido, pero pasa de [`MAX_PIXELS`].
    pub too_large: bool,
    /// Se dejó de medir el documento entero ([`usage::Usage::gave_up`]).
    pub gave_up: bool,
}

/// Sustituye en `doc` las imágenes que ganen al menos un 10 %.
///
/// # Errors
/// `Cancelled` y `Timeout`.
pub(crate) fn recompress(doc: &mut Document, level: Level, ctx: &JobCtx) -> SpResult<Recompressed> {
    let (dpi, quality) = settings(level);
    let usage = usage::find(doc, ctx)?;
    let masks = mask_objects(doc);
    let (mut unmeasured, mut too_large) = (false, false);
    for (&id, object) in &doc.objects {
        let fixed = usage.gave_up || usage.images.get(&id).is_some_and(|u| u.fixed);
        if let Object::Stream(stream) = object
            && fixed
            && !masks.contains(&id)
        {
            ctx.check()?;
            match candidate(doc, stream) {
                Some(c) if c.too_large() => too_large = true,
                Some(_) => unmeasured = true,
                None => {}
            }
        }
    }
    let mut targets: Vec<(ObjectId, Use)> = usage
        .images
        .into_iter()
        .filter(|(id, seen)| !seen.fixed && !masks.contains(id))
        .collect();
    targets.sort_by_key(|(id, _)| *id);

    let mut replaced = 0;
    for (done, &(id, seen)) in targets.iter().enumerate() {
        ctx.check()?;
        ctx.progress(
            0.2 + 0.4 * done as f32 / targets.len() as f32,
            "comprimiendo imágenes",
        );
        let Ok(Object::Stream(stream)) = doc.get_object(id) else {
            continue;
        };
        let Some(candidate) = candidate(doc, stream).filter(|c| !magnified(c, &seen)) else {
            continue;
        };
        if candidate.too_large() {
            too_large = true;
            continue;
        }
        let Some(mut image) = decode(&candidate, stream) else {
            continue;
        };
        let (width, height) = target_size(&candidate, &seen, dpi);
        if (width, height) != (candidate.width, candidate.height) {
            image = image.resize_exact(width, height, FilterType::Triangle);
        }
        ctx.check()?;
        let Some(data) = encode(&image, quality) else {
            continue;
        };
        // Al menos un 10 % menos.
        if data.len() as u64 * 10 > stream.content.len() as u64 * 9 {
            continue;
        }
        if let Ok(Object::Stream(stream)) = doc.get_object_mut(id) {
            replace(stream, width, height, data);
            replaced += 1;
        }
    }
    Ok(Recompressed {
        replaced,
        unmeasured,
        too_large,
        gave_up: usage.gave_up,
    })
}

/// Lo que se usa como máscara o miniatura: recomprimirlo cambiaría bordes y transparencias.
fn mask_objects(doc: &Document) -> HashSet<ObjectId> {
    doc.objects
        .values()
        .filter_map(|object| match object {
            Object::Stream(stream) => Some(&stream.dict),
            Object::Dictionary(dict) => Some(dict),
            _ => None,
        })
        .flat_map(|dict| {
            [&b"SMask"[..], b"Mask", b"Thumb"]
                .into_iter()
                .filter_map(|key| dict.get(key).and_then(Object::as_reference).ok())
        })
        .collect()
}

/// El valor de `key`, sin referencias; `None` si falta o es `null`.
fn value<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let value = doc.dereference(dict.get(key).ok()?).ok()?.1;
    (*value != Object::Null).then_some(value)
}

fn side(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<u32> {
    u32::try_from(value(doc, dict, key)?.as_i64().ok()?)
        .ok()
        .filter(|&n| n >= MIN_SIDE)
}

/// El nombre de un valor que es un nombre o una lista de uno solo.
fn only_name(object: &Object) -> Option<&[u8]> {
    match object {
        Object::Array(items) => match items.as_slice() {
            [item] => item.as_name().ok(),
            _ => None,
        },
        other => other.as_name().ok(),
    }
}

/// Componentes del espacio de color, si es gris o RGB.
fn channels(doc: &Document, space: &Object) -> Option<u8> {
    match space {
        Object::Name(name) => match name.as_slice() {
            b"DeviceGray" => Some(1),
            b"DeviceRGB" => Some(3),
            _ => None,
        },
        Object::Array(items) => {
            let [kind, profile] = items.as_slice() else {
                return None;
            };
            if kind.as_name().ok()? != b"ICCBased" {
                return None;
            }
            let profile = doc.dereference(profile).ok()?.1.as_stream().ok()?;
            let declared = value(doc, &profile.dict, b"N")?.as_i64().ok()?;
            // Un perfil de tres componentes puede ser Lab: se mira qué declara su cabecera.
            let header = profile.get_plain_content_with_limit(MAX_PROFILE).ok()?;
            match (declared, header.get(16..20)?) {
                (1, b"GRAY") => Some(1),
                (3, b"RGB ") => Some(3),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Parámetros de Flate que se saben deshacer: ninguno o el predictor de PNG que case.
fn plain_or_png_predictor(doc: &Document, dict: &Dictionary, width: u32, channels: u8) -> bool {
    let params = match dict.get(b"DecodeParms") {
        Err(_) | Ok(Object::Null) => return true,
        Ok(Object::Array(items)) => match items.as_slice() {
            [Object::Null] => return true,
            [Object::Dictionary(params)] => params,
            _ => return false,
        },
        Ok(Object::Dictionary(params)) => params,
        // Una referencia no la sigue lopdf al descomprimir.
        Ok(_) => return false,
    };
    // Tienen que ser valores directos: lopdf no sigue referencias aquí.
    if params.iter().any(|(_, v)| v.as_i64().is_err()) {
        return false;
    }
    let number = |key: &[u8], default: i64| {
        value(doc, params, key)
            .and_then(|v| v.as_i64().ok())
            .unwrap_or(default)
    };
    match number(b"Predictor", 1) {
        1 => true,
        10..=15 => {
            number(b"Colors", 1) == i64::from(channels)
                && number(b"BitsPerComponent", 8) == 8
                && number(b"Columns", 1) == i64::from(width)
        }
        _ => false,
    }
}

/// `Some` si la imagen se entiende por completo y merece la pena intentarlo.
fn candidate(doc: &Document, stream: &Stream) -> Option<Candidate> {
    let dict = &stream.dict;
    let is_image = value(doc, dict, b"Subtype")?.as_name().ok()? == b"Image";
    let stencil = value(doc, dict, b"ImageMask").is_some_and(|v| v.as_bool().ok() != Some(false));
    let untouchable = [&b"Mask"[..], b"Decode", b"Alternates", b"OPI", b"F"]
        .iter()
        .any(|key| dict.has(key));
    if !is_image || stencil || untouchable || stream.content.len() < MIN_BYTES {
        return None;
    }
    if value(doc, dict, b"BitsPerComponent")?.as_i64().ok()? != 8 {
        return None;
    }
    let width = side(doc, dict, b"Width")?;
    let height = side(doc, dict, b"Height")?;
    let channels = channels(doc, value(doc, dict, b"ColorSpace")?)?;
    let soft_mask = match value(doc, dict, b"SMask") {
        None => false,
        // Con `Matte` los colores van premultiplicados: el error de JPEG se amplificaría.
        Some(Object::Stream(mask)) if !mask.dict.has(b"Matte") => true,
        Some(_) => return None,
    };
    let jpeg = match only_name(dict.get(b"Filter").ok()?)? {
        b"DCTDecode" => {
            if value(doc, dict, b"DecodeParms").is_some()
                || !readable_jpeg(&stream.content, width, height, channels)
            {
                return None;
            }
            true
        }
        b"FlateDecode" if plain_or_png_predictor(doc, dict, width, channels) => false,
        _ => return None,
    };
    Some(Candidate {
        width,
        height,
        channels,
        jpeg,
        soft_mask,
    })
}

/// Un JPEG completo, de 8 bits, del tamaño y los componentes declarados y cuyos colores leen
/// igual el visor y el decodificador.
fn readable_jpeg(bytes: &[u8], width: u32, height: u32, channels: u8) -> bool {
    let end = bytes
        .iter()
        .rposition(|&b| !matches!(b, 0 | b'\r' | b'\n' | b' '))
        .map_or(0, |n| n + 1);
    if !bytes.starts_with(&[0xFF, 0xD8]) || !bytes[..end].ends_with(&[0xFF, 0xD9]) {
        return false;
    }
    let mut adobe = None;
    let mut at = 2;
    while at + 4 <= bytes.len() && bytes[at] == 0xFF {
        let marker = bytes[at + 1];
        if marker == 0xFF {
            at += 1;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        let Some(body) = bytes.get(at + 4..at + 2 + length) else {
            return false;
        };
        match marker {
            // Secuencial o progresivo.
            0xC0..=0xC2 => {
                let [8, h0, h1, w0, w1, count, components @ ..] = body else {
                    return false;
                };
                // Componentes llamados «R», «G», «B»: no van en YCbCr.
                let direct_rgb = components.iter().step_by(3).eq(b"RGB");
                return u32::from(u16::from_be_bytes([*h0, *h1])) == height
                    && u32::from(u16::from_be_bytes([*w0, *w1])) == width
                    && *count == channels
                    && (channels == 1 || (!direct_rgb && matches!(adobe, None | Some(1))));
            }
            // APP14 «Adobe»: el último byte es la transformación de color.
            0xEE if body.starts_with(b"Adobe") && body.len() >= 12 => adobe = Some(body[11]),
            0xDA => return false,
            _ => {}
        }
        at += 2 + length;
    }
    false
}

/// Los píxeles; `None` si los datos no dan exactamente la imagen declarada.
fn decode(candidate: &Candidate, stream: &Stream) -> Option<DynamicImage> {
    let &Candidate {
        width,
        height,
        channels,
        ..
    } = candidate;
    if candidate.jpeg {
        let decoder = JpegDecoder::new(Cursor::new(&stream.content)).ok()?;
        let image = DynamicImage::from_decoder(decoder).ok()?;
        let matches = (image.width(), image.height()) == (width, height)
            && image.color().channel_count() == channels;
        return matches.then_some(image);
    }
    let row = usize::try_from(width).ok()? * usize::from(channels);
    let rows = usize::try_from(height).ok()?;
    // Con predictor cada fila lleva un byte más antes de deshacerlo.
    let data = stream
        .decompressed_content_with_limit((row + 1) * rows)
        .ok()?;
    if data.len() != row * rows {
        return None;
    }
    if channels == 1 {
        GrayImage::from_raw(width, height, data).map(DynamicImage::ImageLuma8)
    } else {
        RgbImage::from_raw(width, height, data).map(DynamicImage::ImageRgb8)
    }
}

/// `true` si en algún eje se dibuja con menos de [`MIN_PPP`].
fn magnified(candidate: &Candidate, seen: &Use) -> bool {
    f64::from(candidate.width) < MIN_PPP * seen.width
        || f64::from(candidate.height) < MIN_PPP * seen.height
}

/// Las dimensiones que se dejan: `dpi` sobre el lado largo de la mayor página que la usa, o más si
/// se dibuja más grande que eso en algún eje. Nunca se amplía.
fn target_size(candidate: &Candidate, seen: &Use, dpi: f64) -> (u32, u32) {
    let (width, height) = (candidate.width, candidate.height);
    if candidate.soft_mask {
        return (width, height);
    }
    let (w, h) = (f64::from(width), f64::from(height));
    let scale = (dpi * seen.page_long / w.max(h))
        .max(dpi * seen.width / w)
        .max(dpi * seen.height / h);
    if scale.is_nan() || scale > MAX_SCALE {
        return (width, height);
    }
    // Menos de 1: cabe en `u32`. El margen evita subir un píxel por el redondeo.
    let shrink = |side: f64| (side * scale - 1e-6).ceil().max(1.0) as u32;
    (shrink(w), shrink(h))
}

fn encode(image: &DynamicImage, quality: u8) -> Option<Vec<u8>> {
    let kind = match image {
        DynamicImage::ImageLuma8(_) => ExtendedColorType::L8,
        DynamicImage::ImageRgb8(_) => ExtendedColorType::Rgb8,
        _ => return None,
    };
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .write_image(image.as_bytes(), image.width(), image.height(), kind)
        .ok()?;
    Some(out)
}

/// Cambia los datos y lo que depende de ellos; el resto del diccionario se queda.
fn replace(stream: &mut Stream, width: u32, height: u32, data: Vec<u8>) {
    for key in [&b"DecodeParms"[..], b"DL"] {
        stream.dict.remove(key);
    }
    stream.dict.set("Filter", "DCTDecode");
    stream.dict.set("Width", i64::from(width));
    stream.dict.set("Height", i64::from(height));
    stream.dict.set("BitsPerComponent", 8);
    stream.set_content(data);
    stream.allows_compression = false;
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use lopdf::dictionary;
    use sp_core::{CancelToken, ErrorCode};

    use super::*;

    #[test]
    fn only_jpegs_read_the_same_way_are_touched() {
        let image = DynamicImage::ImageRgb8(RgbImage::new(32, 24));
        let good = encode(&image, 80).unwrap();
        assert!(readable_jpeg(&good, 32, 24, 3));
        // Otras medidas u otros componentes que los declarados.
        assert!(!readable_jpeg(&good, 24, 32, 3));
        assert!(!readable_jpeg(&good, 32, 24, 1));
        // Cortado.
        assert!(!readable_jpeg(&good[..good.len() - 2], 32, 24, 3));
        // Marca Adobe «sin transformación»: los tres componentes son RGB directo.
        let mut adobe = vec![0xFF, 0xD8, 0xFF, 0xEE, 0, 14];
        adobe.extend_from_slice(b"Adobe\0\x64\0\0\0\0\0");
        adobe.extend_from_slice(&good[2..]);
        assert!(!readable_jpeg(&adobe, 32, 24, 3));
    }

    #[test]
    fn unsupported_predictors_are_left_alone() {
        let doc = Document::new();
        let ok = |params: Dictionary| {
            plain_or_png_predictor(&doc, &dictionary! { "DecodeParms" => params }, 100, 3)
        };
        assert!(ok(
            dictionary! { "Predictor" => 12, "Colors" => 3, "Columns" => 100 }
        ));
        assert!(ok(dictionary! {}));
        // El de TIFF y uno de PNG que no casa.
        assert!(!ok(
            dictionary! { "Predictor" => 2, "Colors" => 3, "Columns" => 100 }
        ));
        assert!(!ok(
            dictionary! { "Predictor" => 12, "Colors" => 3, "Columns" => 99 }
        ));
    }

    #[test]
    fn cancelling_stops_the_image_pass() {
        let mut doc = Document::with_version("1.7");
        let pages = doc.new_object_id();
        let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages });
        doc.objects.insert(
            pages,
            dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] }.into(),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let cancel = CancelToken::new();
        cancel.cancel();

        let error = recompress(&mut doc, Level::Normal, &JobCtx::for_test(cancel));

        assert_eq!(
            error.map(|r| r.replaced).map_err(|e| e.code),
            Err(ErrorCode::Cancelled)
        );
    }
}
