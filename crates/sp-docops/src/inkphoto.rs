//! La firma de una foto: deja solo el trazo, como opacidad sobre fondo transparente.
//!
//! El fondo se estima por zonas (aguanta papel que no es blanco, sombras y luz desigual); lo que
//! es bastante más oscuro que su fondo es tinta. Se quitan las motas y se recorta a lo que ocupa
//! el trazo. Todo en memoria: ni lee ni escribe archivos.

use image::{Rgba, RgbaImage};
use serde::Deserialize;
use sp_core::{ErrorCode, SpError, SpResult};

/// Con qué color queda el trazo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InkTone {
    /// El de la foto.
    #[default]
    Original,
    Black,
    Blue,
}

/// Cómo limpiar la foto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanOptions {
    /// De 0 (solo lo muy oscuro) a 100 (también trazos tenues).
    pub sensitivity: u8,
    pub ink: InkTone,
}

impl Default for CleanOptions {
    fn default() -> Self {
        Self {
            sensitivity: 50,
            ink: InkTone::Original,
        }
    }
}

/// Azul de bolígrafo.
const BLUE: [u8; 3] = [0x1a, 0x3a, 0x8a];

fn nothing() -> SpError {
    SpError::with_user_detail(
        ErrorCode::Unsupported,
        "No se ve ninguna firma en la foto: prueba con más sensibilidad.",
    )
}

/// Lado de una zona de fondo: un octavo del lado menor, sin bajar de esto.
const MIN_CELL: u32 = 8;
/// El fondo de una zona es su gris de este percentil: aguanta que el trazo ocupe buena parte.
const BACKGROUND_PERCENTILE: usize = 90;
/// Cuánto más oscuro que el fondo empieza a contar como tinta, con sensibilidad 0 y 100.
const THRESHOLD: [f32; 2] = [0.40, 0.08];
/// Tramo en el que la opacidad pasa de 0 a 1 (el borde suave).
const SOFT: f32 = 0.12;
/// Una mancha suelta con menos píxeles que esto (o que 1/40000 de la foto) es una mota.
const MIN_SPECK: usize = 6;

/// Gris de un píxel (0–255), sobre blanco si tiene transparencia.
fn luma(p: Rgba<u8>) -> f32 {
    let [r, g, b, a] = p.0.map(f32::from);
    let gray = 0.299 * r + 0.587 * g + 0.114 * b;
    let a = a / 255.0;
    gray * a + 255.0 * (1.0 - a)
}

/// El fondo estimado: una rejilla de grises, uno por zona.
struct Background {
    cell: u32,
    cols: usize,
    rows: usize,
    levels: Vec<f32>,
}

impl Background {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn of(gray: &[f32], width: u32, height: u32) -> Self {
        let cell = (width.min(height) / 8).max(MIN_CELL);
        let (cols, rows) = (
            width.div_ceil(cell) as usize,
            height.div_ceil(cell) as usize,
        );
        let mut levels = Vec::with_capacity(cols * rows);
        for row in 0..rows as u32 {
            for col in 0..cols as u32 {
                let mut histogram = [0usize; 256];
                let mut total = 0usize;
                for y in row * cell..((row + 1) * cell).min(height) {
                    for x in col * cell..((col + 1) * cell).min(width) {
                        let level = gray[(y * width + x) as usize].clamp(0.0, 255.0) as usize;
                        histogram[level] += 1;
                        total += 1;
                    }
                }
                let wanted = total * BACKGROUND_PERCENTILE / 100;
                let mut seen = 0usize;
                let mut level = 255usize;
                for (value, count) in histogram.iter().enumerate() {
                    seen += count;
                    if seen > wanted {
                        level = value;
                        break;
                    }
                }
                levels.push(level as f32);
            }
        }
        Self {
            cell,
            cols,
            rows,
            levels,
        }
    }

    /// El fondo en un píxel: entre los centros de las cuatro zonas que lo rodean.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn at(&self, x: u32, y: u32) -> f32 {
        let place = |v: u32, count: usize| {
            let f = (v as f32 / self.cell as f32 - 0.5).clamp(0.0, (count - 1) as f32);
            let low = f.floor() as usize;
            (low, (low + 1).min(count - 1), f - f.floor())
        };
        let (c0, c1, tx) = place(x, self.cols);
        let (r0, r1, ty) = place(y, self.rows);
        let level = |r: usize, c: usize| self.levels[r * self.cols + c];
        let top = level(r0, c0) * (1.0 - tx) + level(r0, c1) * tx;
        let bottom = level(r1, c0) * (1.0 - tx) + level(r1, c1) * tx;
        top * (1.0 - ty) + bottom * ty
    }
}

/// Pone a cero las manchas sueltas (píxeles vecinos, también en diagonal) de menos de `min` píxeles.
fn drop_specks(alpha: &mut [u8], width: usize, height: usize, min: usize) {
    let mut seen = vec![false; alpha.len()];
    let mut stack = Vec::new();
    let mut blob = Vec::new();
    for start in 0..alpha.len() {
        if alpha[start] == 0 || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        blob.clear();
        while let Some(at) = stack.pop() {
            blob.push(at);
            let (x, y) = (at % width, at / width);
            for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    let next = ny * width + nx;
                    if alpha[next] != 0 && !seen[next] {
                        seen[next] = true;
                        stack.push(next);
                    }
                }
            }
        }
        if blob.len() < min {
            for &at in &blob {
                alpha[at] = 0;
            }
        }
    }
}

/// El trazo de `photo` sobre fondo transparente, recortado a lo que ocupa.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn clean_signature(photo: &RgbaImage, options: CleanOptions) -> SpResult<RgbaImage> {
    let (width, height) = photo.dimensions();
    if width == 0 || height == 0 {
        return Err(nothing());
    }
    let gray: Vec<f32> = photo.pixels().map(|p| luma(*p)).collect();
    let background = Background::of(&gray, width, height);

    let sensitivity = f32::from(options.sensitivity.min(100)) / 100.0;
    let from = THRESHOLD[0] + (THRESHOLD[1] - THRESHOLD[0]) * sensitivity;
    let mut alpha = vec![0u8; gray.len()];
    for y in 0..height {
        for x in 0..width {
            let i = (y * width + x) as usize;
            let paper = background.at(x, y).max(1.0);
            let darker = ((paper - gray[i]) / paper).clamp(0.0, 1.0);
            let t = ((darker - from) / SOFT).clamp(0.0, 1.0);
            // Borde suave.
            alpha[i] = (t * t * (3.0 - 2.0 * t) * 255.0).round() as u8;
        }
    }
    let (w, h) = (width as usize, height as usize);
    drop_specks(&mut alpha, w, h, MIN_SPECK.max(w * h / 40_000));

    // Lo que ocupa el trazo.
    let mut bounds: Option<[u32; 4]> = None;
    for y in 0..height {
        for x in 0..width {
            if alpha[(y * width + x) as usize] == 0 {
                continue;
            }
            let b = bounds.get_or_insert([x, y, x, y]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    let [x0, y0, x1, y1] = bounds.ok_or_else(nothing)?;
    let margin = ((x1 - x0).max(y1 - y0) / 50).clamp(2, 12);
    let (left, top) = (x0.saturating_sub(margin), y0.saturating_sub(margin));
    let (right, bottom) = ((x1 + margin).min(width - 1), (y1 + margin).min(height - 1));

    Ok(RgbaImage::from_fn(
        right - left + 1,
        bottom - top + 1,
        |x, y| {
            let (sx, sy) = (left + x, top + y);
            let a = alpha[(sy * width + sx) as usize];
            if a == 0 {
                return Rgba([0; 4]);
            }
            let [r, g, b] = match options.ink {
                InkTone::Original => {
                    let [r, g, b, _] = photo.get_pixel(sx, sy).0;
                    [r, g, b]
                }
                InkTone::Black => [0; 3],
                InkTone::Blue => BLUE,
            };
            Rgba([r, g, b, a])
        },
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const W: u32 = 400;
    const H: u32 = 240;

    /// Papel con la luz cayendo de izquierda (claro) a derecha (en sombra), del color `paper`.
    fn paper(paper: [f32; 3]) -> RgbaImage {
        RgbaImage::from_fn(W, H, |x, _| {
            #[allow(clippy::cast_precision_loss)]
            let light = 1.0 - 0.45 * (x as f32 / W as f32);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let c = paper.map(|v| (v * light) as u8);
            Rgba([c[0], c[1], c[2], 255])
        })
    }

    /// Multiplica el color de un rectángulo por `keep` (0 = negro; 0.88 = un renglón tenue).
    fn darken(img: &mut RgbaImage, [x0, y0, x1, y1]: [u32; 4], keep: [f32; 3]) {
        for y in y0..y1 {
            for x in x0..x1 {
                let p = img.get_pixel_mut(x, y);
                for (i, k) in keep.iter().enumerate() {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    {
                        p.0[i] = (f32::from(p.0[i]) * k) as u8;
                    }
                }
            }
        }
    }

    /// Un trazo en forma de «L» tumbada entre x 100–300 e y 90–150.
    const STROKE: [[u32; 4]; 2] = [[100, 90, 108, 150], [108, 142, 300, 150]];

    fn signed(color: [f32; 3], keep: [f32; 3]) -> RgbaImage {
        let mut img = paper(color);
        for part in STROKE {
            darken(&mut img, part, keep);
        }
        img
    }

    const WHITE: [f32; 3] = [250.0, 250.0, 250.0];
    const INK: [f32; 3] = [0.15, 0.15, 0.3];

    #[test]
    fn keeps_the_stroke_and_drops_shadow_ruled_line_and_specks() {
        let mut photo = signed(WHITE, INK);
        // Un renglón tenue de lado a lado y dos motas.
        darken(&mut photo, [0, 200, W, 202], [0.88; 3]);
        darken(&mut photo, [20, 20, 22, 22], [0.1; 3]);
        darken(&mut photo, [380, 30, 382, 31], [0.1; 3]);

        let out = clean_signature(&photo, CleanOptions::default()).unwrap();

        // Recortada al trazo (200 × 60) con un margen pequeño.
        assert!((200..=224).contains(&out.width()), "{}", out.width());
        assert!((60..=84).contains(&out.height()), "{}", out.height());
        let (mx, my) = ((out.width() - 200) / 2, (out.height() - 60) / 2);
        // El trazo, opaco; el papel de dentro de la «L» y las esquinas, transparentes.
        assert!(out.get_pixel(mx + 4, my + 20).0[3] > 230);
        assert!(out.get_pixel(mx + 150, my + 56).0[3] > 230);
        assert_eq!(out.get_pixel(mx + 100, my + 20).0[3], 0);
        assert_eq!(out.get_pixel(0, 0).0[3], 0);
        assert_eq!(out.get_pixel(out.width() - 1, 0).0[3], 0);
        // Solo queda tinta donde estaba el trazo.
        let stray = out
            .enumerate_pixels()
            .filter(|(x, y, p)| {
                let (x, y) = (i64::from(*x) - i64::from(mx), i64::from(*y) - i64::from(my));
                let on_stroke = (-2..10).contains(&x) && (-2..62).contains(&y)
                    || (-2..202).contains(&x) && (50..62).contains(&y);
                p.0[3] > 0 && !on_stroke
            })
            .count();
        assert_eq!(stray, 0);
    }

    #[test]
    fn works_on_paper_that_is_not_white() {
        let out =
            clean_signature(&signed([225.0, 205.0, 150.0], INK), CleanOptions::default()).unwrap();
        assert!((200..=224).contains(&out.width()), "{}", out.width());
        let opaque = out.pixels().filter(|p| p.0[3] > 230).count();
        // El trazo ocupa 8×60 + 192×8 píxeles.
        assert!((1700..=2400).contains(&opaque), "{opaque}");
    }

    #[test]
    fn a_photo_with_no_signature_is_an_error() {
        let mut photo = paper(WHITE);
        darken(&mut photo, [0, 200, W, 202], [0.88; 3]);
        let e = clean_signature(&photo, CleanOptions::default()).unwrap_err();
        assert_eq!(e.code, ErrorCode::Unsupported);
        assert!(format!("{e:?}").contains("No se ve ninguna firma"), "{e:?}");
        // Una imagen sin píxeles tampoco rompe nada.
        assert!(clean_signature(&RgbaImage::new(0, 0), CleanOptions::default()).is_err());
    }

    #[test]
    fn ink_is_the_original_or_the_one_chosen() {
        let photo = signed(WHITE, INK);
        let pick = |ink| {
            let out = clean_signature(
                &photo,
                CleanOptions {
                    ink,
                    ..CleanOptions::default()
                },
            )
            .unwrap();
            let (mx, my) = ((out.width() - 200) / 2, (out.height() - 60) / 2);
            out.get_pixel(mx + 150, my + 56).0
        };
        let [r, g, b, a] = pick(InkTone::Original);
        assert!(a > 230 && b > r && r == g, "{r} {g} {b} {a}");
        assert_eq!(pick(InkTone::Black)[..3], [0, 0, 0]);
        assert_eq!(pick(InkTone::Blue)[..3], BLUE);
    }

    #[test]
    fn a_faint_stroke_needs_more_sensitivity() {
        // A lápiz: solo un 18 % más oscuro que el papel.
        let photo = signed(WHITE, [0.82; 3]);
        let with = |sensitivity| {
            clean_signature(
                &photo,
                CleanOptions {
                    sensitivity,
                    ink: InkTone::Black,
                },
            )
        };
        assert!(with(20).is_err());
        let out = with(95).unwrap();
        assert!((200..=224).contains(&out.width()), "{}", out.width());
    }
}
