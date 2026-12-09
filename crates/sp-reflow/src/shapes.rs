//! Formas sueltas de una página fija (spec 2026-12-08 §6.7): casillas, recuadros y rayas que no
//! son rejilla de tabla.

use sp_pdf::{PathKind, PathObj, Rect, Rgba};

/// Dos caminos con cajas a menos de esto (pt) por lado son la misma forma (relleno + trazo).
const SAME_BOX: f32 = 1.0;
/// Grosor mínimo (pt) de un trazo.
const MIN_STROKE: f32 = 0.25;

/// Figura de una forma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    Rect,
    RoundRect,
    /// Recta de la esquina superior izquierda a la inferior derecha de la caja (horizontal o
    /// vertical si la caja es plana).
    Line,
}

/// Forma con su caja (pt), relleno y trazo `(grosor en pt, color)`; el blanco no se pinta.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub bbox: Rect,
    pub kind: ShapeKind,
    pub fill: Option<Rgba>,
    pub stroke: Option<(f32, Rgba)>,
}

fn visible(c: Rgba) -> Option<Rgba> {
    let white = c.0 >= 250 && c.1 >= 250 && c.2 >= 250;
    (c.3 > 0 && !white).then_some(c)
}

fn near(a: &Rect, b: &Rect) -> bool {
    (a.x0 - b.x0).abs() <= SAME_BOX
        && (a.y0 - b.y0).abs() <= SAME_BOX
        && (a.x1 - b.x1).abs() <= SAME_BOX
        && (a.y1 - b.y1).abs() <= SAME_BOX
}

/// Formas de `paths` (en su orden): las polilíneas, recta a recta; las formas complejas
/// (`Other`) no se dibujan. Relleno y trazo de la misma caja se funden; las invisibles se
/// descartan.
pub(crate) fn shapes_of(paths: &[PathObj]) -> Vec<Shape> {
    let mut out: Vec<Shape> = Vec::new();
    let mut push = |s: Shape| {
        if s.fill.is_none() && s.stroke.is_none() {
            return;
        }
        match out
            .iter_mut()
            .find(|o| o.kind == s.kind && near(&o.bbox, &s.bbox))
        {
            Some(o) => {
                o.fill = o.fill.or(s.fill);
                o.stroke = o.stroke.or(s.stroke);
            }
            None => out.push(s),
        }
    };
    for p in paths {
        let stroke = p
            .stroke
            .and_then(visible)
            .map(|c| (p.stroke_width.max(MIN_STROKE), c));
        let fill = p.fill.and_then(visible);
        match p.kind {
            PathKind::FilledRect | PathKind::RoundedRect => push(Shape {
                bbox: p.bbox,
                kind: if p.kind == PathKind::RoundedRect {
                    ShapeKind::RoundRect
                } else {
                    ShapeKind::Rect
                },
                fill,
                stroke,
            }),
            // Una raya rellena (rectángulo fino) se dibuja como trazo de su grosor.
            PathKind::Line => {
                let thick = p.bbox.width().min(p.bbox.height()).max(MIN_STROKE);
                push(Shape {
                    bbox: p.bbox,
                    kind: ShapeKind::Line,
                    fill: None,
                    stroke: stroke.or(fill.map(|c| (thick, c))),
                });
            }
            PathKind::Polyline => {
                for &(x0, y0, x1, y1) in &p.segments {
                    push(Shape {
                        bbox: Rect {
                            x0: x0.min(x1),
                            y0: y0.min(y1),
                            x1: x0.max(x1),
                            y1: y0.max(y1),
                        },
                        kind: ShapeKind::Line,
                        fill: None,
                        stroke,
                    });
                }
            }
            PathKind::Other => {}
        }
    }
    out
}
