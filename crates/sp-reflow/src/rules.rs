//! Filetes (spec 2026-12-08 §6.7): trazos horizontales largos fuera de las tablas, como la raya
//! bajo cada título de un CV. En Word van como borde inferior de un párrafo.

use sp_pdf::{PathKind, PathObj, Rect, Rgba};

/// Fracción mínima del ancho de la página.
const MIN_WIDTH_FRAC: f32 = 0.3;
/// Alto máximo del trazo o del relleno (pt).
const MAX_THICK: f32 = 3.0;
/// Margen alrededor de una tabla dentro del que un trazo es su borde (pt).
const TABLE_MARGIN: f32 = 2.0;
/// Dos trazos a menos de esto en vertical (pt) y solapados son el mismo filete (muchos PDF
/// pintan cada línea dos veces: trazo y relleno fino).
const SAME_Y: f32 = 1.5;
/// Grosor mínimo que se escribe (pt).
const MIN_WIDTH: f32 = 0.25;

/// Filete horizontal de una página.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuleLine {
    pub x0: f32,
    pub x1: f32,
    /// Centro vertical (pt, desde arriba).
    pub y: f32,
    /// Grosor (pt).
    pub width: f32,
    pub color: Rgba,
}

impl RuleLine {
    pub(crate) fn bbox(&self) -> Rect {
        Rect {
            x0: self.x0,
            y0: self.y - self.width / 2.0,
            x1: self.x1,
            y1: self.y + self.width / 2.0,
        }
    }
}

fn grow(r: Rect, d: f32) -> Rect {
    Rect {
        x0: r.x0 - d,
        y0: r.y0 - d,
        x1: r.x1 + d,
        y1: r.y1 + d,
    }
}

/// Filetes de una página de ancho `page_width`: trazos (o rellenos de ≤ 3 pt de alto)
/// horizontales de ≥ 30 % del ancho, que no tocan `text` ni caen en (o junto a) `tables`; de
/// arriba abajo, con los duplicados fundidos.
pub(crate) fn detect_rules(
    paths: &[PathObj],
    page_width: f32,
    text: &[Rect],
    tables: &[Rect],
) -> Vec<RuleLine> {
    let mut found: Vec<RuleLine> = paths
        .iter()
        .filter_map(|p| {
            let h = p.bbox.height();
            if h > MAX_THICK || p.bbox.width() < MIN_WIDTH_FRAC * page_width {
                return None;
            }
            let (color, width) = match p.kind {
                PathKind::Line => (p.stroke.or(p.fill)?, p.stroke_width.max(h.min(1.0))),
                PathKind::FilledRect => (p.fill.or(p.stroke)?, h),
                PathKind::RoundedRect | PathKind::Polyline | PathKind::Other => return None,
            };
            if color.3 == 0 {
                return None;
            }
            let rule = RuleLine {
                x0: p.bbox.x0,
                x1: p.bbox.x1,
                y: (p.bbox.y0 + p.bbox.y1) / 2.0,
                width: width.max(MIN_WIDTH),
                color,
            };
            let bb = rule.bbox();
            let clear = !text.iter().any(|t| t.intersects(&bb))
                && !tables
                    .iter()
                    .any(|t| grow(*t, TABLE_MARGIN).intersects(&bb));
            clear.then_some(rule)
        })
        .collect();
    found.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut out: Vec<RuleLine> = Vec::with_capacity(found.len());
    for r in found {
        if let Some(last) = out.last_mut() {
            let overlap = last.x1.min(r.x1) - last.x0.max(r.x0);
            let shorter = (last.x1 - last.x0).min(r.x1 - r.x0);
            if (r.y - last.y).abs() <= SAME_Y && overlap >= 0.5 * shorter {
                last.x0 = last.x0.min(r.x0);
                last.x1 = last.x1.max(r.x1);
                last.width = last.width.max(r.width);
                continue;
            }
        }
        out.push(r);
    }
    out
}
