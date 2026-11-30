//! Miniaturas de imágenes para la lista de «Imágenes → PDF».

use crate::commands::validate_input_path;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use sp_convert::Format;
use sp_core::{ErrorCode, SpError, SpResult};
use std::io::Cursor;
use std::path::Path;

/// Formatos que se previsualizan. HEIC queda fuera: la interfaz muestra un marcador.
const PREVIEWABLE: [Format; 6] = [
    Format::Jpg,
    Format::Png,
    Format::Gif,
    Format::Bmp,
    Format::Tiff,
    Format::Webp,
];

const MIN_PX: u32 = 32;
const MAX_PX: u32 = 512;

/// Decodifica la imagen, la reduce a `max_px` (32–512) de lado mayor y devuelve un PNG como
/// `data:` URL. Valida la ruta (local, existente, extensión de imagen) antes de leerla.
pub fn thumbnail_data_url(path: &Path, max_px: u32) -> SpResult<String> {
    let canon = validate_input_path(path, &PREVIEWABLE)?;
    let side = max_px.clamp(MIN_PX, MAX_PX);
    let io = |e: String| SpError::with_detail(ErrorCode::Io, e);
    let unreadable =
        |e: image::ImageError| SpError::with_detail(ErrorCode::Unsupported, e.to_string());
    let mut decoder = ImageReader::open(&canon)
        .map_err(|e| io(e.to_string()))?
        .with_guessed_format()
        .map_err(|e| io(e.to_string()))?
        .into_decoder()
        .map_err(unreadable)?;
    // El tope de memoria que aplica `ImageReader::decode`.
    let mut limits = Limits::default();
    limits.reserve(decoder.total_bytes()).map_err(unreadable)?;
    decoder.set_limits(limits).map_err(unreadable)?;
    // Como al ponerla en el PDF: una foto girada por EXIF se ve (y mide) derecha.
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let img = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    // Girar después de reducir: la caja es cuadrada y así no se copia la imagen entera.
    let mut thumb = img.thumbnail(side, side);
    drop(img);
    thumb.apply_orientation(orientation);
    let mut png = Cursor::new(Vec::new());
    thumb
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|e| io(e.to_string()))?;
    Ok(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(png.into_inner())
    ))
}
