//! Creación de PDF a partir de imágenes.

use crate::PdfService;
use image::{DynamicImage, ImageReader};
use pdfium_render::prelude::*;
use serde::{Deserialize, Serialize};
use sp_core::{ErrorCode, SpError, SpResult};
use std::fs::File;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

const A4_W: f32 = 595.276;
const A4_H: f32 = 841.89;
/// Margen «pequeño» en puntos.
const SMALL_MARGIN: f32 = 20.0;

/// Tamaño de página: A4 o igual al de la imagen (a 72 dpi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageSize {
    #[default]
    A4,
    Auto,
}

/// Margen alrededor de la imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Margin {
    #[default]
    Small,
    None,
}

/// Orientación de la página.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    /// Apaisada si la imagen es más ancha que alta; vertical en otro caso.
    #[default]
    Auto,
}

/// Opciones de imágenes → PDF. `merge` lo interpreta quien lanza el trabajo (un PDF o uno por imagen).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", default)]
pub struct ImageToPdfOptions {
    pub page: PageSize,
    pub margin: Margin,
    pub orientation: Orientation,
    pub merge: bool,
}

/// Un fotograma listo para colocar en una página.
enum Frame {
    /// JPEG sin girar: se incrusta tal cual (sin recomprimir).
    Jpeg {
        path: PathBuf,
        w: u32,
        h: u32,
    },
    Pixels(DynamicImage),
}

impl Frame {
    fn size(&self) -> (u32, u32) {
        match self {
            Frame::Jpeg { w, h, .. } => (*w, *h),
            Frame::Pixels(i) => (i.width(), i.height()),
        }
    }
}

fn unsupported(detail: impl Into<String>) -> SpError {
    SpError::with_detail(ErrorCode::Unsupported, detail)
}

pub(crate) fn engine_err(e: impl std::fmt::Debug) -> SpError {
    SpError::with_detail(ErrorCode::EngineFailed, format!("{e:?}"))
}

/// Orientación EXIF (1–8) del archivo, si la hay.
fn exif_orientation(path: &Path) -> Option<u32> {
    let file = File::open(path).ok()?;
    let exif = exif::Reader::new()
        .read_from_container(&mut BufReader::new(file))
        .ok()?;
    exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?
        .value
        .get_uint(0)
}

fn decode_error(path: &Path, e: impl std::fmt::Display) -> SpError {
    unsupported(format!("{}: {e}", path.display()))
}

/// Decodifica el primer fotograma aplicando la orientación EXIF.
fn decode_first(path: &Path, orientation: Option<u32>) -> SpResult<DynamicImage> {
    let mut img = ImageReader::open(path)?
        .with_guessed_format()?
        .decode()
        .map_err(|e| decode_error(path, e))?;
    if let Some(o) = orientation
        && let Some(o) = u8::try_from(o)
            .ok()
            .and_then(image::metadata::Orientation::from_exif)
    {
        img.apply_orientation(o);
    }
    Ok(img)
}

/// Fotogramas posteriores de un TIFF multipágina (el primero lo decodifica `image`).
fn tiff_extra_frames(path: &Path) -> SpResult<Vec<DynamicImage>> {
    use tiff::decoder::{Decoder, DecodingResult};
    let mut dec =
        Decoder::new(BufReader::new(File::open(path)?)).map_err(|e| decode_error(path, e))?;
    let mut out = Vec::new();
    while dec.more_images() {
        dec.next_image().map_err(|e| decode_error(path, e))?;
        let (w, h) = dec.dimensions().map_err(|e| decode_error(path, e))?;
        let color = dec.colortype().map_err(|e| decode_error(path, e))?;
        let data = dec.read_image().map_err(|e| decode_error(path, e))?;
        let img = match (data, color) {
            (DecodingResult::U8(d), tiff::ColorType::Gray(8)) => {
                image::GrayImage::from_raw(w, h, d).map(DynamicImage::ImageLuma8)
            }
            (DecodingResult::U8(d), tiff::ColorType::GrayA(8)) => {
                image::GrayAlphaImage::from_raw(w, h, d).map(DynamicImage::ImageLumaA8)
            }
            (DecodingResult::U8(d), tiff::ColorType::RGB(8)) => {
                image::RgbImage::from_raw(w, h, d).map(DynamicImage::ImageRgb8)
            }
            (DecodingResult::U8(d), tiff::ColorType::RGBA(8)) => {
                image::RgbaImage::from_raw(w, h, d).map(DynamicImage::ImageRgba8)
            }
            _ => None,
        };
        out.push(
            img.ok_or_else(|| unsupported("fotograma TIFF con formato de color no soportado"))?,
        );
    }
    Ok(out)
}

fn load_frames(path: &Path) -> SpResult<Vec<Frame>> {
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let format = reader
        .format()
        .ok_or_else(|| unsupported("formato de imagen desconocido"))?;
    let orientation = exif_orientation(path);
    let rotated = orientation.is_some_and(|o| o != 1);
    if format == image::ImageFormat::Jpeg && !rotated {
        let (w, h) = reader
            .into_dimensions()
            .map_err(|e| decode_error(path, e))?;
        return Ok(vec![Frame::Jpeg {
            path: path.to_path_buf(),
            w,
            h,
        }]);
    }
    drop(reader);
    let mut frames = vec![Frame::Pixels(decode_first(path, orientation)?)];
    if format == image::ImageFormat::Tiff {
        frames.extend(tiff_extra_frames(path)?.into_iter().map(Frame::Pixels));
    }
    Ok(frames)
}

/// Página y colocación de la imagen, en puntos.
struct Layout {
    page_w: f32,
    page_h: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

fn layout(opts: &ImageToPdfOptions, w: u32, h: u32) -> Layout {
    let (w, h) = (w as f32, h as f32);
    let m = match opts.margin {
        Margin::Small => SMALL_MARGIN,
        Margin::None => 0.0,
    };
    match opts.page {
        PageSize::Auto => Layout {
            page_w: w + 2.0 * m,
            page_h: h + 2.0 * m,
            x: m,
            y: m,
            w,
            h,
        },
        PageSize::A4 => {
            let (pw, ph) = match opts.orientation {
                Orientation::Auto if w > h => (A4_H, A4_W),
                Orientation::Auto => (A4_W, A4_H),
            };
            let scale = ((pw - 2.0 * m) / w).min((ph - 2.0 * m) / h);
            let (iw, ih) = (w * scale, h * scale);
            Layout {
                page_w: pw,
                page_h: ph,
                x: (pw - iw) / 2.0,
                y: (ph - ih) / 2.0,
                w: iw,
                h: ih,
            }
        }
    }
}

impl PdfService {
    /// Crea el archivo `out` con una página por imagen (o por fotograma en TIFF multipágina; GIF:
    /// el primero). No sobrescribe: falla si `out` ya existe (se abre con `create_new`) y, si la
    /// escritura falla, borra solo el archivo creado aquí. Aplica la orientación EXIF.
    /// Para nombres automáticos usa [`images_to_pdf_with`](Self::images_to_pdf_with) con el
    /// manejador de `sp_core::create_output`.
    pub fn images_to_pdf(
        &self,
        images: &[PathBuf],
        opts: &ImageToPdfOptions,
        out: &Path,
    ) -> SpResult<()> {
        let bytes = self.images_to_pdf_bytes(images, opts, &|_, _| Ok(()))?;
        let mut file = File::create_new(out)?;
        let written = file.write_all(&bytes).and_then(|()| file.flush());
        if let Err(e) = written {
            drop(file);
            let _ = std::fs::remove_file(out);
            return Err(e.into());
        }
        Ok(())
    }

    /// Como [`images_to_pdf`](Self::images_to_pdf) pero escribe en `out` (p. ej. el manejador
    /// ya abierto de `sp_core::create_output`); no toca el sistema de archivos. El PDF se arma
    /// entero en memoria y solo entonces se escribe, así un fallo de decodificación no deja un
    /// archivo a medias. `step(hechas, total)` se llama antes de cada imagen y puede abortar
    /// (cancelación) devolviendo `Err`.
    pub fn images_to_pdf_with(
        &self,
        images: &[PathBuf],
        opts: &ImageToPdfOptions,
        out: &mut dyn Write,
        step: &dyn Fn(usize, usize) -> SpResult<()>,
    ) -> SpResult<()> {
        let bytes = self.images_to_pdf_bytes(images, opts, step)?;
        out.write_all(&bytes)?;
        out.flush()?;
        Ok(())
    }

    /// Construye el PDF y lo devuelve como bytes; ver [`images_to_pdf_with`](Self::images_to_pdf_with).
    pub fn images_to_pdf_bytes(
        &self,
        images: &[PathBuf],
        opts: &ImageToPdfOptions,
        step: &dyn Fn(usize, usize) -> SpResult<()>,
    ) -> SpResult<Vec<u8>> {
        if images.is_empty() {
            return Err(unsupported("sin imágenes"));
        }
        let mut doc = self.pdfium.create_new_pdf().map_err(engine_err)?;
        for (i, path) in images.iter().enumerate() {
            step(i, images.len())?;
            for frame in load_frames(path)? {
                let (w, h) = frame.size();
                let l = layout(opts, w, h);
                let size =
                    PdfPagePaperSize::Custom(PdfPoints::new(l.page_w), PdfPoints::new(l.page_h));
                let mut page = doc
                    .pages_mut()
                    .create_page_at_end(size)
                    .map_err(engine_err)?;
                place(&doc, &mut page, frame, &l)?;
            }
        }
        step(images.len(), images.len())?;
        doc.save_to_bytes().map_err(engine_err)
    }
}

fn place<'a>(
    doc: &PdfDocument<'a>,
    page: &mut PdfPage<'a>,
    frame: Frame,
    l: &Layout,
) -> SpResult<()> {
    let (x, y) = (PdfPoints::new(l.x), PdfPoints::new(l.y));
    let (w, h) = (PdfPoints::new(l.w), PdfPoints::new(l.h));
    let pixels = match frame {
        Frame::Jpeg { path, .. } => {
            let embedded =
                PdfPageImageObject::new_from_jpeg_file(doc, &path).and_then(|mut obj| {
                    obj.scale(l.w, l.h)?;
                    obj.translate(x, y)?;
                    page.objects_mut().add_image_object(obj).map(|_| ())
                });
            if embedded.is_ok() {
                return Ok(());
            }
            // PDFium no pudo incrustar el JPEG tal cual: se decodifica y se incrusta como píxeles.
            decode_first(&path, None)?
        }
        Frame::Pixels(img) => img,
    };
    page.objects_mut()
        .create_image_object(x, y, &pixels, Some(w), Some(h))
        .map(|_| ())
        .map_err(engine_err)
}
