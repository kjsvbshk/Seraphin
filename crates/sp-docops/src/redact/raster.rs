//! Las páginas como imagen: dibujarlas, tachar sobre los píxeles, codificarlas y, para la copia
//! que es toda imágenes, escribir el PDF página a página sin juntarlas en memoria.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use image::RgbaImage;
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageEncoder};
use sp_core::{ErrorCode, SpError, SpResult};
use sp_pdf::PdfDoc;

use crate::elements::Box2;

/// Puntos por pulgada de las páginas que pasan a ser imagen, y lo mínimo si no caben.
const DPI: f64 = 200.0;
const MIN_DPI: f64 = 100.0;
pub(super) const MAX_PIXELS: f64 = 40_000_000.0;
/// Lado más corto y más largo, en píxeles, de una página convertida.
const MIN_SIDE: f64 = 16.0;
const MAX_SIDE: f64 = 30_000.0;
const JPEG_QUALITY: u8 = 82;
/// Si sin pérdida ocupa más que los píxeles entre esto, se prueba con JPEG.
const POOR_RATIO: usize = 16;

/// Una página del documento de partida.
pub(super) struct Shape {
    /// Tamaño como se ve, en unidades del PDF.
    pub size: (f32, f32),
    /// Puntos por unidad (`/UserUnit`).
    pub unit: f64,
}

/// Una página convertida en imagen.
pub(super) struct Picture {
    pub width: u32,
    pub height: u32,
    pub gray: bool,
    /// JPEG; si no, Flate con el predictor `Up` de PNG.
    pub jpeg: bool,
    pub data: Vec<u8>,
}

/// La página como la enseña el visor, a `width` píxeles de ancho.
pub(super) fn render(doc: &PdfDoc<'_>, index: usize, width: f64) -> SpResult<RgbaImage> {
    // El tope de píxeles ya está dentro de `width`.
    doc.render_page(index, width.round().max(1.0) as u32)
}

/// Los píxeles de una zona en una imagen de `px` de una página de `size`, ampliada `grow`.
pub(super) fn pixels(
    area: &Box2,
    size: (f32, f32),
    px: (u32, u32),
    grow: i64,
) -> (u32, u32, u32, u32) {
    let sx = f64::from(px.0) / f64::from(size.0);
    let sy = f64::from(px.1) / f64::from(size.1);
    let clamp = |v: i64, max: u32| u32::try_from(v.clamp(0, i64::from(max))).unwrap_or(0);
    let x0 = (f64::from(area.x) * sx).floor() as i64 - grow;
    let y0 = (f64::from(area.y) * sy).floor() as i64 - grow;
    let x1 = (f64::from(area.x + area.w) * sx).ceil() as i64 + grow;
    let y1 = (f64::from(area.y + area.h) * sy).ceil() as i64 + grow;
    (
        clamp(x0, px.0),
        clamp(y0, px.1),
        clamp(x1, px.0),
        clamp(y1, px.1),
    )
}

/// El ancho en píxeles al que se convierte la página (base 0) `index`.
///
/// # Errors
/// `TooLarge` si no cabe ni a 100 ppp; `Unsupported` si sus medidas no dan una imagen.
fn target_width(index: usize, page: &Shape) -> SpResult<f64> {
    let inches = |units: f32| f64::from(units) * page.unit / 72.0;
    let (w, h) = (inches(page.size.0), inches(page.size.1));
    let number = index + 1;
    let dpi = DPI.min((MAX_PIXELS / (w * h)).sqrt() * 0.999);
    if dpi < MIN_DPI {
        return Err(SpError::with_user_detail(
            ErrorCode::TooLarge,
            format!("La página {number} es demasiado grande para convertirla en imagen."),
        ));
    }
    let sides = [w * dpi, h * dpi];
    if !sides.iter().all(|&s| (MIN_SIDE..=MAX_SIDE).contains(&s)) {
        return Err(SpError::with_user_detail(
            ErrorCode::Unsupported,
            format!("La página {number} tiene unas medidas que no permiten convertirla en imagen."),
        ));
    }
    Ok(w * dpi)
}

/// Dibuja la página y pinta en negro sus zonas, ampliadas un píxel, antes de codificarla.
pub(super) fn picture(
    original: &PdfDoc<'_>,
    index: usize,
    page: &Shape,
    areas: &[Box2],
) -> SpResult<Picture> {
    let mut image = render(original, index, target_width(index, page)?)?;
    let (width, height) = image.dimensions();
    for area in areas {
        let (x0, y0, x1, y1) = pixels(area, page.size, (width, height), 1);
        for y in y0..y1 {
            for x in x0..x1 {
                image.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
    }
    encode(width, height, image.into_raw())
}

fn encode(width: u32, height: u32, mut data: Vec<u8>) -> SpResult<Picture> {
    // Sobre blanco y sin el canal de transparencia, en el mismo búfer.
    let count = data.len() / 4;
    let mut gray = true;
    for i in 0..count {
        let [r, g, b, a] = [0, 1, 2, 3].map(|c| data[i * 4 + c]);
        let alpha = u32::from(a);
        let over = |c: u8| ((u32::from(c) * alpha + 255 * (255 - alpha)) / 255) as u8;
        let [r, g, b] = [over(r), over(g), over(b)];
        gray &= r == g && g == b;
        data[i * 3] = r;
        data[i * 3 + 1] = g;
        data[i * 3 + 2] = b;
    }
    data.truncate(count * 3);
    if gray {
        for i in 0..count {
            data[i] = data[i * 3];
        }
        data.truncate(count);
    }

    let channels = if gray { 1 } else { 3 };
    let row = width as usize * channels;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    let mut above = vec![0; row];
    let mut filtered = vec![0; row + 1];
    // `Up`.
    filtered[0] = 2;
    for line in data.chunks_exact(row) {
        for (out, (&now, &before)) in filtered[1..].iter_mut().zip(line.iter().zip(&above)) {
            *out = now.wrapping_sub(before);
        }
        encoder.write_all(&filtered)?;
        above.copy_from_slice(line);
    }
    let lossless = encoder.finish()?;

    // Fotos y escaneados con grano: sin pérdida apenas se reducen.
    if lossless.len() > data.len() / POOR_RATIO {
        let mut jpeg = Vec::new();
        let kind = if gray {
            ExtendedColorType::L8
        } else {
            ExtendedColorType::Rgb8
        };
        JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
            .write_image(&data, width, height, kind)
            .map_err(|_| {
                SpError::with_detail(ErrorCode::EngineFailed, "no se pudo codificar la imagen")
            })?;
        if jpeg.len() < lossless.len() / 5 * 4 {
            return Ok(Picture {
                width,
                height,
                gray,
                jpeg: true,
                data: jpeg,
            });
        }
    }
    Ok(Picture {
        width,
        height,
        gray,
        jpeg: false,
        data: lossless,
    })
}

/// Un PDF que solo tiene imágenes, escrito según llegan las páginas.
pub(super) struct ImagePdf {
    out: BufWriter<File>,
    /// Bytes escritos.
    at: u64,
    /// Dónde empieza cada objeto, desde el 3 (el 1 es el catálogo y el 2 el árbol de páginas).
    offsets: Vec<u64>,
    pages: Vec<usize>,
}

impl ImagePdf {
    pub fn create(path: &Path) -> SpResult<Self> {
        let mut pdf = Self {
            out: BufWriter::new(File::create_new(path)?),
            at: 0,
            offsets: Vec::new(),
            pages: Vec::new(),
        };
        pdf.write(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n")?;
        Ok(pdf)
    }

    fn write(&mut self, bytes: &[u8]) -> SpResult<()> {
        self.out.write_all(bytes)?;
        self.at += bytes.len() as u64;
        Ok(())
    }

    /// Escribe un objeto nuevo y devuelve su número.
    fn object(&mut self, dict: &str, stream: Option<&[u8]>) -> SpResult<usize> {
        let id = self.offsets.len() + 3;
        self.offsets.push(self.at);
        self.write(format!("{id} 0 obj\n").as_bytes())?;
        match stream {
            Some(data) => {
                self.write(format!("<< {dict} /Length {} >>\nstream\n", data.len()).as_bytes())?;
                self.write(data)?;
                self.write(b"\nendstream")?;
            }
            None => self.write(format!("<< {dict} >>").as_bytes())?,
        }
        self.write(b"\nendobj\n")?;
        Ok(id)
    }

    /// Una página de `size` unidades llena con `picture`.
    pub fn page(&mut self, picture: &Picture, page: &Shape) -> SpResult<()> {
        let (colors, space) = if picture.gray {
            (1, "/DeviceGray")
        } else {
            (3, "/DeviceRGB")
        };
        let filter = if picture.jpeg {
            "/Filter /DCTDecode".to_owned()
        } else {
            format!(
                "/Filter /FlateDecode /DecodeParms << /Predictor 12 /Colors {colors} /Columns {} >>",
                picture.width
            )
        };
        let image = self.object(
            &format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {space} /BitsPerComponent 8 {filter}",
                picture.width, picture.height
            ),
            Some(&picture.data),
        )?;
        let (w, h) = page.size;
        let content = self.object(
            "",
            Some(format!("q {w:.4} 0 0 {h:.4} 0 0 cm /Im Do Q").as_bytes()),
        )?;
        let unit = if (page.unit - 1.0).abs() > f64::EPSILON {
            format!("/UserUnit {:.4}", page.unit)
        } else {
            String::new()
        };
        let id = self.object(
            &format!(
                "/Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.4} {h:.4}] {unit} /Resources << /XObject << /Im {image} 0 R >> >> /Contents {content} 0 R"
            ),
            None,
        )?;
        self.pages.push(id);
        Ok(())
    }

    pub fn finish(mut self) -> SpResult<()> {
        let tree = self.at;
        let kids: Vec<String> = self.pages.iter().map(|id| format!("{id} 0 R")).collect();
        self.write(
            format!(
                "2 0 obj\n<< /Type /Pages /Count {} /Kids [{}] >>\nendobj\n",
                kids.len(),
                kids.join(" ")
            )
            .as_bytes(),
        )?;
        let catalog = self.at;
        self.write(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n")?;
        let table = self.at;
        let size = self.offsets.len() + 3;
        let mut xref = format!("xref\n0 {size}\n0000000000 65535 f \n");
        for offset in [catalog, tree].iter().chain(&self.offsets) {
            xref.push_str(&format!("{offset:010} 00000 n \n"));
        }
        self.write(xref.as_bytes())?;
        self.write(
            format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n")
                .as_bytes(),
        )?;
        self.out.flush()?;
        Ok(())
    }
}
