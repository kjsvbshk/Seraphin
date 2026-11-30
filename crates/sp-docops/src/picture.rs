//! Las imágenes que se ponen sobre las páginas (marca de agua, Editar y Firmar).
//!
//! Son archivos del usuario: se miran su tamaño y sus dimensiones antes de decodificarlos (tope de
//! 40 megapíxeles y de memoria) y sus rutas no salen en ningún mensaje.

use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use lopdf::{Dictionary, Object, Stream, dictionary};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult};

use crate::overlay::Overlay;

/// Megapíxeles que se aceptan.
const MAX_PIXELS: u64 = 40_000_000;
/// Peso máximo del archivo de la imagen.
const MAX_FILE: u64 = 64 * 1024 * 1024;
/// Memoria máxima del decodificador.
const MAX_ALLOC: u64 = 512 * 1024 * 1024;

fn refuse(why: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

/// Los píxeles de la imagen, ya listos para el PDF.
pub(crate) struct Picture {
    pub width: u32,
    pub height: u32,
    data: Pixels,
}

impl Picture {
    /// Bytes que guarda en memoria.
    pub fn retained(&self) -> u64 {
        let bytes = match &self.data {
            Pixels::Jpeg { bytes, .. } => bytes.len(),
            Pixels::Flate { data, alpha, .. } => data.len() + alpha.as_ref().map_or(0, Vec::len),
        };
        bytes as u64
    }
}

enum Pixels {
    /// El JPEG tal cual (RGB o gris).
    Jpeg { bytes: Vec<u8>, gray: bool },
    /// 8 bits por componente en `colors`, con Flate y, si la imagen tiene transparencia, su
    /// máscara.
    Flate {
        data: Vec<u8>,
        colors: Colors,
        alpha: Option<Vec<u8>>,
    },
}

/// El espacio de color de dispositivo en que se escribe una imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Colors {
    Rgb,
    Cmyk,
    Gray,
}

impl Colors {
    fn name(self) -> &'static str {
        match self {
            Self::Rgb => "DeviceRGB",
            Self::Cmyk => "DeviceCMYK",
            Self::Gray => "DeviceGray",
        }
    }

    /// Un color RGB (0–255) en este espacio, de 0 a 1 (CMYK sin perfil: `K` = 1 − máx.).
    pub fn convert(self, [r, g, b]: [u8; 3]) -> Vec<f32> {
        let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0);
        match self {
            Self::Rgb => vec![r, g, b],
            Self::Gray => vec![0.299 * r + 0.587 * g + 0.114 * b],
            Self::Cmyk => {
                let k = 1.0 - r.max(g).max(b);
                if k >= 1.0 {
                    return vec![0.0, 0.0, 0.0, 1.0];
                }
                let ink = |v: f32| (1.0 - v - k) / (1.0 - k);
                vec![ink(r), ink(g), ink(b), k]
            }
        }
    }
}

/// Un componente de 0 a 1 en un byte.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn inflate(data: &[u8]) -> SpResult<Vec<u8>> {
    use std::io::Read as _;
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .read_to_end(&mut out)
        .map_err(|_| broken_image())?;
    Ok(out)
}

/// `picture` en `colors` y, con `opaque`, sin transparencia (aplanada sobre blanco): lo que
/// necesita un PDF/A cuyo perfil de salida no es RGB, o PDF/A-1, que no admite transparencia.
/// Si ya vale, sale tal cual.
///
/// # Errors
/// `Unsupported` si no se puede decodificar.
pub(crate) fn adapt(picture: Picture, colors: Colors, opaque: bool) -> SpResult<Picture> {
    let (width, height) = (picture.width, picture.height);
    let (rgb, alpha) = match picture.data {
        // El gris vale con cualquier perfil de salida.
        Pixels::Jpeg { gray: true, .. } => return Ok(picture),
        Pixels::Jpeg { .. } if colors == Colors::Rgb => return Ok(picture),
        Pixels::Flate {
            colors: Colors::Rgb,
            ref alpha,
            ..
        } if colors == Colors::Rgb && (alpha.is_none() || !opaque) => return Ok(picture),
        Pixels::Jpeg { bytes, .. } => {
            let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg)
                .map_err(|_| broken_image())?;
            (decoded.into_rgb8().into_raw(), None)
        }
        Pixels::Flate { data, alpha, .. } => {
            (inflate(&data)?, alpha.map(|a| inflate(&a)).transpose()?)
        }
    };
    let flatten = opaque && alpha.is_some();
    let components = match colors {
        Colors::Rgb => 3,
        Colors::Cmyk => 4,
        Colors::Gray => 1,
    };
    let mut data = Vec::with_capacity(rgb.len() / 3 * components);
    for (i, pixel) in rgb.as_chunks::<3>().0.iter().enumerate() {
        let mut pixel = *pixel;
        if flatten && let Some(a) = alpha.as_ref().and_then(|a| a.get(i)) {
            let a = u16::from(*a);
            // Sobre blanco: c·a + 255·(1 − a).
            pixel = pixel.map(|c| {
                u8::try_from((u16::from(c) * a + 255 * (255 - a) + 127) / 255).unwrap_or(255)
            });
        }
        data.extend(colors.convert(pixel).into_iter().map(byte));
    }
    drop(rgb);
    Ok(Picture {
        width,
        height,
        data: Pixels::Flate {
            data: deflate(&data)?,
            colors,
            alpha: if flatten {
                None
            } else {
                alpha.map(|a| deflate(&a)).transpose()?
            },
        },
    })
}

fn broken_image() -> SpError {
    refuse(
        "No se pudo leer la imagen: el archivo está dañado o no es una imagen PNG o JPEG válida.",
    )
}

/// Lo que se sabe de una imagen sin decodificarla.
pub(crate) struct Source {
    /// La ruta canonicalizada.
    pub path: PathBuf,
    /// Píxeles que dice su cabecera.
    pub pixels: u64,
    /// Lo que pesa el archivo.
    pub bytes: u64,
}

fn check_format(format: Option<ImageFormat>) -> SpResult<()> {
    if matches!(format, Some(ImageFormat::Png | ImageFormat::Jpeg)) {
        Ok(())
    } else {
        Err(refuse("La imagen tiene que ser un archivo PNG o JPEG."))
    }
}

/// Píxeles de una imagen de `width` × `height`, si no son demasiados.
fn pixel_count((width, height): (u32, u32)) -> SpResult<u64> {
    let pixels = u64::from(width) * u64::from(height);
    match pixels {
        0 => Err(broken_image()),
        1..=MAX_PIXELS => Ok(pixels),
        _ => Err(refuse(
            "La imagen es demasiado grande: el máximo son 40 megapíxeles.",
        )),
    }
}

/// Comprueba el archivo y lee su cabecera. `missing` es lo que se dice si no está.
///
/// # Errors
/// `Unsupported` si no es un PNG o un JPEG o es demasiado grande; `Io` (con `missing`) si no se
/// encuentra.
pub(crate) fn inspect(path: &Path, missing: &str) -> SpResult<Source> {
    let missing = || SpError::with_user_detail(ErrorCode::Io, missing);
    let path = std::fs::canonicalize(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => missing(),
        _ => e.into(),
    })?;
    if !path.is_file() {
        return Err(missing());
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if !matches!(extension.as_deref(), Some("png" | "jpg" | "jpeg")) {
        return Err(refuse("La imagen tiene que ser un archivo PNG o JPEG."));
    }
    let bytes = std::fs::metadata(&path)?.len();
    if bytes > MAX_FILE {
        return Err(refuse("La imagen pesa demasiado (el máximo son 64 MB)."));
    }
    let reader = ImageReader::open(&path)?
        .with_guessed_format()
        .map_err(|_| broken_image())?;
    check_format(reader.format())?;
    let decoder = reader.into_decoder().map_err(|_| broken_image())?;
    let pixels = pixel_count(decoder.dimensions())?;
    Ok(Source {
        path,
        pixels,
        bytes,
    })
}

/// Lee, orienta y prepara la imagen de [`inspect`].
///
/// # Errors
/// `Unsupported` si está dañada (o ha cambiado y ya no vale); `Io`; `Cancelled`.
pub(crate) fn load(source: &Source, ctx: &JobCtx) -> SpResult<Picture> {
    let bytes = std::fs::read(&source.path)?;
    ctx.check()?;

    let reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|_| broken_image())?;
    let format = reader.format();
    check_format(format)?;
    let mut decoder = reader.into_decoder().map_err(|_| broken_image())?;
    // Antes de decodificar nada.
    let (width, height) = decoder.dimensions();
    // Otra vez: el archivo puede haber cambiado.
    pixel_count((width, height))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    decoder.set_limits(limits).map_err(|_| broken_image())?;
    // Se decodifica siempre, aunque el JPEG vaya tal cual: así un archivo dañado se rechaza aquí.
    let mut decoded = DynamicImage::from_decoder(decoder).map_err(|_| broken_image())?;
    ctx.check()?;

    // `image` da `Rgb8` también a los JPEG de 4 componentes (CMYK, YCCK), que ya convierte al
    // decodificar: solo se pasan tal cual los que el PDF leería igual que el decodificador.
    let straight = orientation == Orientation::NoTransforms;
    let kept = (format == Some(ImageFormat::Jpeg) && straight)
        .then(|| jpeg_passthrough(&bytes))
        .flatten();
    if let Some(gray) = kept {
        return Ok(Picture {
            width,
            height,
            data: Pixels::Jpeg { bytes, gray },
        });
    }
    drop(bytes);
    decoded.apply_orientation(orientation);
    let (width, height) = (decoded.width(), decoded.height());
    let (rgb, alpha) = if decoded.color().has_alpha() {
        let rgba = decoded.into_rgba8();
        let mut rgb = Vec::with_capacity(rgba.as_raw().len() / 4 * 3);
        let mut alpha = Vec::with_capacity(rgba.as_raw().len() / 4);
        for pixel in rgba.as_raw().as_chunks::<4>().0 {
            rgb.extend_from_slice(&pixel[..3]);
            alpha.push(pixel[3]);
        }
        drop(rgba);
        // Si nada es transparente, la máscara sobra.
        let opaque = alpha.iter().all(|&a| a == 255);
        (rgb, (!opaque).then_some(alpha))
    } else {
        (decoded.into_rgb8().into_raw(), None)
    };
    ctx.check()?;
    Ok(Picture {
        width,
        height,
        data: Pixels::Flate {
            data: deflate(&rgb)?,
            colors: Colors::Rgb,
            alpha: alpha.map(|a| deflate(&a)).transpose()?,
        },
    })
}

/// `Some(es_gris)` si el JPEG se puede incrustar tal cual: un solo componente, o tres sin marca
/// Adobe o con la de YCbCr. Los de cuatro (CMYK, YCCK, a menudo invertidos) y el RGB directo de
/// Adobe se vuelven a codificar.
fn jpeg_passthrough(bytes: &[u8]) -> Option<bool> {
    let (mut components, mut adobe) = (None, None);
    let mut at = 2;
    while at + 4 <= bytes.len() && bytes[at] == 0xFF {
        let marker = bytes[at + 1];
        if marker == 0xFF {
            at += 1;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        let body = bytes.get(at + 4..at + 2 + length)?;
        match marker {
            // Cualquier SOF (no DHT, JPG ni DAC).
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                components = Some(*body.get(5)?);
                break;
            }
            // APP14 «Adobe»: el último byte es la transformación de color.
            0xEE if body.starts_with(b"Adobe") && body.len() >= 12 => adobe = Some(body[11]),
            0xDA => break,
            _ => {}
        }
        at += 2 + length;
    }
    match (components?, adobe) {
        (1, _) => Some(true),
        (3, None | Some(1)) => Some(false),
        _ => None,
    }
}

fn deflate(data: &[u8]) -> SpResult<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(data)?;
    Ok(encoder.finish()?)
}

/// Añade la imagen (y su máscara) al PDF de superposición.
pub(crate) fn add(overlay: &mut Overlay, picture: Picture) -> Object {
    let (width, height) = (picture.width, picture.height);
    let base = |color: &str| {
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => i64::from(width),
            "Height" => i64::from(height),
            "ColorSpace" => color,
            "BitsPerComponent" => 8,
        }
    };
    let stream = |mut dict: Dictionary, filter: &str, data: Vec<u8>| {
        dict.set("Filter", filter);
        let mut stream = Stream::new(dict, data);
        stream.allows_compression = false;
        stream
    };
    let id = match picture.data {
        Pixels::Jpeg { bytes, gray } => {
            let space = if gray { "DeviceGray" } else { "DeviceRGB" };
            let mut dict = base(space);
            dict.set("Interpolate", true);
            overlay.doc.add_object(stream(dict, "DCTDecode", bytes))
        }
        Pixels::Flate {
            data,
            colors,
            alpha,
        } => {
            let mut dict = base(colors.name());
            dict.set("Interpolate", true);
            if let Some(alpha) = alpha {
                let mask = overlay
                    .doc
                    .add_object(stream(base("DeviceGray"), "FlateDecode", alpha));
                dict.set("SMask", mask);
            }
            overlay.doc.add_object(stream(dict, "FlateDecode", data))
        }
    };
    id.into()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn colors_convert_without_profiles() {
        assert_eq!(Colors::Cmyk.convert([0, 0, 0]), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(Colors::Cmyk.convert([255, 255, 255]), [0.0, 0.0, 0.0, 0.0]);
        let wine = Colors::Cmyk.convert([0x72, 0x2f, 0x38]);
        assert!((wine[3] - (1.0 - 114.0 / 255.0)).abs() < 1e-4, "{wine:?}");
        assert!(wine[0].abs() < 1e-4 && wine[1] > 0.5, "{wine:?}");
        assert_eq!(Colors::Gray.convert([255, 255, 255]), [1.0]);
        assert_eq!(Colors::Rgb.convert([255, 0, 0]), [1.0, 0.0, 0.0]);
    }

    /// Dos píxeles rojos: uno opaco y otro transparente del todo.
    fn red_with_alpha() -> Picture {
        Picture {
            width: 2,
            height: 1,
            data: Pixels::Flate {
                data: deflate(&[255, 0, 0, 255, 0, 0]).unwrap(),
                colors: Colors::Rgb,
                alpha: Some(deflate(&[255, 0]).unwrap()),
            },
        }
    }

    fn pixels(picture: &Picture) -> (Vec<u8>, Colors, bool) {
        match &picture.data {
            Pixels::Flate {
                data,
                colors,
                alpha,
            } => (inflate(data).unwrap(), *colors, alpha.is_some()),
            Pixels::Jpeg { .. } => panic!("JPEG"),
        }
    }

    #[test]
    fn adapt_flattens_on_white_and_converts() {
        let kept = adapt(red_with_alpha(), Colors::Rgb, false).unwrap();
        assert_eq!(
            pixels(&kept),
            (vec![255, 0, 0, 255, 0, 0], Colors::Rgb, true)
        );

        let flat = adapt(red_with_alpha(), Colors::Rgb, true).unwrap();
        assert_eq!(
            pixels(&flat),
            (vec![255, 0, 0, 255, 255, 255], Colors::Rgb, false)
        );

        let cmyk = adapt(red_with_alpha(), Colors::Cmyk, true).unwrap();
        assert_eq!(
            pixels(&cmyk),
            (vec![0, 255, 255, 0, 0, 0, 0, 0], Colors::Cmyk, false)
        );

        let gray = adapt(red_with_alpha(), Colors::Gray, false).unwrap();
        assert_eq!(pixels(&gray), (vec![76, 76], Colors::Gray, true));
    }
}
