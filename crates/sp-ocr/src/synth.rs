//! De un resultado de OCR a la entrada del motor de la Fase 3: un [`PageContent`] con glifos
//! sintéticos, y la imagen de la página con las palabras tapadas (fondo de PowerPoint).
//!
//! Las palabras se suponen de izquierda a derecha (ningún idioma admitido va al revés) y el
//! texto, horizontal.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use sp_pdf::{Glyph, ImageObj, PageContent, Rect, Rgba, union_coverage};

use crate::{OcrLine, OcrWord, Recognized};

/// Las palabras con menos confianza (de 0 a 100) se descartan.
pub const MIN_WORD_CONF: f32 = 30.0;

/// Puntos de letra por punto de `x_size`: la medida de Tesseract es menor que el cuerpo (Times
/// ~1,09 y Calibri ~1,16 en las páginas del corpus).
const SIZE_PER_X_SIZE: f32 = 1.12;
/// Las líneas cuyo tamaño dista de la mediana como mucho esta fracción toman la mediana: el
/// ruido del OCR no inventa títulos.
const SIZE_TOL: f32 = 0.15;
const MIN_SIZE_PT: f32 = 0.5;
/// Hueco mínimo entre palabras (em): por encima del que `sp_reflow` usa para separarlas.
const WORD_GAP_EM: f32 = 0.26;
/// Hasta este hueco (em) dos caracteres CJK de palabras seguidas van juntos; más es otra columna.
const CJK_JOIN_EM: f32 = 0.75;
/// Ancho por carácter (em) que se respeta al separar cajas que se montan.
const MIN_CHAR_EM: f32 = 0.1;
/// Caja vertical del glifo respecto a la línea base (em), como en `sp_pdf`.
const ASCENT_EM: f32 = 0.8;
const DESCENT_EM: f32 = 0.2;
/// Una imagen que cubre al menos esta fracción de la página es el propio escaneo; si ninguna
/// llega, lo son todas cuando entre todas llegan (escaneos en tiras).
pub const SCAN_COVERAGE: f32 = 0.8;
/// Margen (px) que se tapa alrededor de la caja de una palabra…
const ERASE_MARGIN: u32 = 2;
/// …y grosor (px) del anillo exterior del que sale el color de relleno.
const RING: u32 = 3;

/// Contenido de la página ya derecha, en puntos: el texto reconocido como glifos (Arial negra) y
/// las imágenes de `images` que no sean el propio escaneo.
///
/// El escaneo no se conserva (su texto se vería dos veces): las imágenes que cubren cada una
/// [`SCAN_COVERAGE`] de la página o, si ninguna llega, todas cuando su unión llega.
///
/// `images` vienen de la página tal como se renderizó para el OCR (antes de enderezarla); si
/// `r.rotation` no es 0 se giran con ella, y las que no se puedan girar cuentan en
/// `skipped_images`. No hay caminos ni texto ilegible.
#[must_use]
pub fn synthetic_page(r: &Recognized, images: Vec<ImageObj>) -> PageContent {
    let dpi = r.dpi.max(1) as f32;
    let to_pt = |px: f32| px * 72.0 / dpi;
    let (width, height) = (to_pt(r.width_px as f32), to_pt(r.height_px as f32));

    let lines: Vec<(&OcrLine, Vec<&OcrWord>)> = r
        .lines
        .iter()
        .filter_map(|line| {
            let mut words: Vec<&OcrWord> = line.words.iter().filter(|w| w.is_usable()).collect();
            words.sort_by(|a, b| a.bbox.x0.total_cmp(&b.bbox.x0));
            (!words.is_empty()).then_some((line, words))
        })
        .collect();
    let sizes = line_sizes(lines.iter().map(|(line, words)| {
        let chars = words.iter().map(|w| w.text.chars().count()).sum();
        (to_pt(line.x_size) * SIZE_PER_X_SIZE, chars)
    }));

    let mut glyphs = Vec::new();
    for ((line, words), size) in lines.iter().zip(sizes) {
        let mut boxes: Vec<WordBox> = words
            .iter()
            .map(|w| WordBox::new(w, to_pt(w.bbox.x0), to_pt(w.bbox.x1), size))
            .collect();
        separate(&mut boxes, size);
        push_line(&mut glyphs, &boxes, to_pt(line.baseline), size);
    }

    let (images, skipped_images) = upright_images(images, r.rotation, width, height);
    PageContent {
        width,
        height,
        glyphs,
        images,
        skipped_images,
        ..PageContent::default()
    }
}

impl OcrWord {
    /// La palabra sirve: confianza de [`MIN_WORD_CONF`] o más y algún carácter visible. Las
    /// demás ni se escriben ni se borran del fondo.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        self.conf >= MIN_WORD_CONF && self.text.chars().any(|c| !c.is_whitespace())
    }
}

/// Tamaño final de cada línea a partir de `(tamaño, caracteres)`: el de la mediana (ponderada
/// por caracteres) si está cerca de ella; si no, el suyo al medio punto.
fn line_sizes(lines: impl Iterator<Item = (f32, usize)>) -> Vec<f32> {
    let lines: Vec<(f32, usize)> = lines.collect();
    let mut sorted = lines.clone();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: usize = sorted.iter().map(|(_, chars)| chars).sum();
    let mut seen = 0;
    let median = sorted
        .iter()
        .find(|(_, chars)| {
            seen += chars;
            2 * seen >= total
        })
        .map_or(0.0, |(size, _)| *size);
    lines
        .into_iter()
        .map(|(size, _)| {
            let size = if (size - median).abs() <= SIZE_TOL * median {
                median
            } else {
                (size * 2.0).round() / 2.0
            };
            size.max(MIN_SIZE_PT)
        })
        .collect()
}

/// Palabra con su extensión horizontal en puntos.
struct WordBox {
    chars: Vec<char>,
    x0: f32,
    x1: f32,
}

impl WordBox {
    /// `word` debe ser [usable](OcrWord::is_usable).
    fn new(word: &OcrWord, x0: f32, x1: f32, size: f32) -> Self {
        let chars: Vec<char> = word.text.chars().filter(|c| !c.is_whitespace()).collect();
        let mut out = Self { chars, x0, x1 };
        if out.x1 <= out.x0 {
            out.x1 = out.x0 + out.min_width(size);
        }
        out
    }

    fn min_width(&self, size: f32) -> f32 {
        MIN_CHAR_EM * size * self.chars.len() as f32
    }
}

/// `true` si entre `a` y `b` no se escribe espacio: los dos son CJK.
fn joins_without_space(a: &WordBox, b: &WordBox) -> bool {
    a.chars.last().is_some_and(|&c| is_cjk(c)) && b.chars.first().is_some_and(|&c| is_cjk(c))
}

/// Ideogramas, kana y puntuación de ancho completo. El coreano no: separa las palabras.
fn is_cjk(c: char) -> bool {
    matches!(
        c,
        '\u{2E80}'..='\u{312F}'
            | '\u{3190}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FF01}'..='\u{FF9F}'
            | '\u{20000}'..='\u{3FFFF}'
    )
}

/// Deja entre palabras seguidas al menos [`WORD_GAP_EM`] (salvo entre caracteres CJK):
/// recorta el final de la anterior y, si no basta, desplaza el principio de la siguiente.
fn separate(boxes: &mut [WordBox], size: f32) {
    let gap = WORD_GAP_EM * size;
    for i in 1..boxes.len() {
        let (done, rest) = boxes.split_at_mut(i);
        let (Some(prev), Some(next)) = (done.last_mut(), rest.first_mut()) else {
            continue;
        };
        if joins_without_space(prev, next) || next.x0 - prev.x1 >= gap {
            continue;
        }
        let narrowest = (prev.x0 + prev.min_width(size)).min(prev.x1);
        prev.x1 = (next.x0 - gap).max(narrowest).min(prev.x1);
        if next.x0 - prev.x1 < gap {
            next.x0 = prev.x1 + gap;
            next.x1 = next.x1.max(next.x0 + next.min_width(size));
        }
    }
}

/// Añade los glifos de una línea: cada carácter ocupa una parte igual de su palabra y entre
/// palabras va un glifo espacio.
fn push_line(glyphs: &mut Vec<Glyph>, boxes: &[WordBox], baseline: f32, size: f32) {
    let glyph = |ch: char, x0: f32, x1: f32| Glyph {
        ch,
        bbox: Rect {
            x0,
            y0: baseline - ASCENT_EM * size,
            x1,
            y1: baseline + DESCENT_EM * size,
        },
        baseline,
        font: "Arial".to_owned(),
        size,
        bold: false,
        italic: false,
        color: Rgba(0, 0, 0, 255),
        rotation_deg: 0.0,
    };
    let mut prev: Option<&WordBox> = None;
    for word in boxes {
        if let Some(prev) = prev {
            if !joins_without_space(prev, word) {
                glyphs.push(glyph(' ', prev.x1, word.x0));
            } else if (0.0..=CJK_JOIN_EM * size).contains(&(word.x0 - prev.x1))
                && let Some(last) = glyphs.last_mut()
            {
                // El hueco de tinta entre ideogramas no es un espacio: se cierra.
                last.bbox.x1 = word.x0;
            }
        }
        let advance = (word.x1 - word.x0) / word.chars.len() as f32;
        glyphs.extend(word.chars.iter().enumerate().map(|(i, &ch)| {
            let x0 = word.x0 + advance * i as f32;
            glyph(ch, x0, x0 + advance)
        }));
        prev = Some(word);
    }
}

/// Quita el propio escaneo y gira el resto como la página. Devuelve también cuántas no se
/// pudieron girar.
fn upright_images(
    images: Vec<ImageObj>,
    rotation: u16,
    width: f32,
    height: f32,
) -> (Vec<ImageObj>, usize) {
    // Medidas de la página antes de enderezarla, que es donde están las imágenes.
    let (src_w, src_h) = match rotation {
        90 | 270 => (height, width),
        _ => (width, height),
    };
    let covers = |i: &ImageObj| i.bbox.share_of_page(src_w, src_h) >= SCAN_COVERAGE;
    let images: Vec<ImageObj> = if images.iter().any(covers) {
        images.into_iter().filter(|i| !covers(i)).collect()
    } else if union_coverage(images.iter().map(|i| i.bbox), src_w, src_h) >= SCAN_COVERAGE {
        Vec::new()
    } else {
        images
    };
    if !matches!(rotation, 90 | 180 | 270) {
        return (images, 0);
    }
    let candidates = images.len();
    let turned: Vec<ImageObj> = images
        .into_iter()
        .filter_map(|image| turn_image(image, rotation, src_w, src_h))
        .collect();
    let skipped = candidates - turned.len();
    (turned, skipped)
}

/// Gira la imagen `rotation` grados en horario (90, 180 o 270) dentro de una página de
/// `src_w`×`src_h`. `None` si su PNG no se puede decodificar o codificar.
fn turn_image(image: ImageObj, rotation: u16, src_w: f32, src_h: f32) -> Option<ImageObj> {
    let decoded = image::load_from_memory_with_format(&image.png, ImageFormat::Png).ok()?;
    let b = image.bbox;
    let (turned, bbox): (DynamicImage, Rect) = match rotation {
        90 => (
            decoded.rotate90(),
            Rect {
                x0: src_h - b.y1,
                y0: b.x0,
                x1: src_h - b.y0,
                y1: b.x1,
            },
        ),
        180 => (
            decoded.rotate180(),
            Rect {
                x0: src_w - b.x1,
                y0: src_h - b.y1,
                x1: src_w - b.x0,
                y1: src_h - b.y0,
            },
        ),
        _ => (
            decoded.rotate270(),
            Rect {
                x0: b.y0,
                y0: src_w - b.x1,
                x1: b.y1,
                y1: src_w - b.x0,
            },
        ),
    };
    let mut png = Vec::new();
    turned
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some(ImageObj { bbox, png, ..image })
}

/// Rectángulo de píxeles `[x0, x1) × [y0, y1)` dentro de la imagen.
#[derive(Clone, Copy)]
struct Area {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl Area {
    fn grow(self, by: u32, width: u32, height: u32) -> Self {
        Self {
            x0: self.x0.saturating_sub(by),
            y0: self.y0.saturating_sub(by),
            x1: self.x1.saturating_add(by).min(width),
            y1: self.y1.saturating_add(by).min(height),
        }
    }

    fn contains(self, x: u32, y: u32) -> bool {
        (self.x0..self.x1).contains(&x) && (self.y0..self.y1).contains(&y)
    }

    fn pixels(self) -> impl Iterator<Item = (u32, u32)> {
        (self.y0..self.y1).flat_map(move |y| (self.x0..self.x1).map(move |x| (x, y)))
    }
}

/// `image` (la página **ya derecha**, a la misma escala que `r`) con cada palabra
/// [usable](OcrWord::is_usable) tapada con el color que la rodea, para que no se vea dos veces
/// bajo el texto editable. Las que [`synthetic_page`] descarta se dejan como están.
#[must_use]
pub fn erase_words(mut image: RgbImage, r: &Recognized) -> RgbImage {
    let (width, height) = image.dimensions();
    // `as` satura: una caja fuera de la imagen queda en su borde.
    let clamp = |v: f32, max: u32| (v.max(0.0) as u32).min(max);
    for word in r.words().filter(|w| w.is_usable()) {
        let b = word.bbox;
        // Una caja del todo fuera de la imagen no tapa nada (ni su borde).
        if b.x1 <= 0.0 || b.y1 <= 0.0 || b.x0 >= width as f32 || b.y0 >= height as f32 {
            continue;
        }
        let area = Area {
            x0: clamp(b.x0.floor(), width),
            y0: clamp(b.y0.floor(), height),
            x1: clamp(b.x1.ceil(), width),
            y1: clamp(b.y1.ceil(), height),
        }
        .grow(ERASE_MARGIN, width, height);
        let ring = area.grow(RING, width, height);
        // Sin anillo (la caja es toda la imagen) manda el color de la propia caja.
        let Some(fill) =
            median_colour(&image, ring.pixels().filter(|&(x, y)| !area.contains(x, y)))
                .or_else(|| median_colour(&image, area.pixels()))
        else {
            continue;
        };
        for (x, y) in area.pixels() {
            image.put_pixel(x, y, fill);
        }
    }
    image
}

/// Mediana por canal de los píxeles indicados; `None` si no hay ninguno.
fn median_colour(image: &RgbImage, pixels: impl Iterator<Item = (u32, u32)>) -> Option<Rgb<u8>> {
    let mut histograms = [[0_u32; 256]; 3];
    let mut count = 0_u64;
    for (x, y) in pixels {
        let pixel = image.get_pixel(x, y);
        for (histogram, &value) in histograms.iter_mut().zip(&pixel.0) {
            histogram[usize::from(value)] += 1;
        }
        count += 1;
    }
    (count > 0).then(|| {
        Rgb(histograms.map(|histogram| {
            let mut seen = 0_u64;
            (0..=u8::MAX)
                .find(|&value| {
                    seen += u64::from(histogram[usize::from(value)]);
                    2 * seen >= count
                })
                .unwrap_or(u8::MAX)
        }))
    })
}
