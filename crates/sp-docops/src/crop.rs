//! Recortar: fijar el `CropBox` de las páginas elegidas con `qpdf --update-from-json`.
//!
//! El área llega en coordenadas del visor (`CropBox ∩ MediaBox` con `/Rotate` aplicado, origen
//! arriba a la izquierda) de una página de referencia. Cada página elegida se recorta por la
//! misma fracción de su propia zona visible. El contenido no se toca: lo de fuera queda en el
//! archivo, solo deja de verse.
//!
//! `TrimBox`, `BleedBox` y `ArtBox` se limitan al `CropBox` nuevo (si no tienen nada en común con
//! él, pasan a ser él).

use std::path::Path;

use serde_json::{Map, Value, json};
use sp_core::{ErrorCode, SpError, SpResult};

use crate::deliver::Expected;
use crate::elements::Box2;
use crate::inspect::Facts;
use crate::job::Job;
use crate::objects::rewrite;
use crate::overlay::{self, Rect, View};

/// Lado mínimo del área, en unidades del visor.
const MIN_SIDE: f64 = 10.0;
/// Lo que se perdona al comprobar que el área cabe en la página (decimales de la interfaz).
const SLACK: f64 = 0.01;
/// Cajas que no pueden salirse del `CropBox`.
const INNER_BOXES: [&str; 3] = ["/TrimBox", "/BleedBox", "/ArtBox"];

pub(crate) const HIDES: &str = "Recortar oculta lo que queda fuera del área, pero no lo borra: sigue dentro del archivo y otro programa puede mostrarlo.";

fn refuse(why: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

/// Lo que se puede rechazar sin abrir el PDF.
///
/// # Errors
/// `Unsupported` si el área no es finita o mide menos de 10 × 10.
pub(crate) fn check(area: &Box2) -> SpResult<()> {
    let numbers = [area.x, area.y, area.w, area.h];
    if !numbers.iter().all(|n| n.is_finite() && n.abs() <= 1.0e7) {
        return Err(refuse("El área no es válida."));
    }
    if f64::from(area.w) < MIN_SIDE || f64::from(area.h) < MIN_SIDE {
        return Err(refuse(
            "El área es demasiado pequeña: tiene que medir al menos 10 × 10 puntos.",
        ));
    }
    Ok(())
}

/// Un número de PDF con cuatro decimales como mucho.
fn number(n: f64) -> Value {
    json!((n * 10_000.0).round() / 10_000.0)
}

fn array(r: Rect) -> Value {
    Value::Array(r.iter().map(|&n| number(n)).collect())
}

/// Una zona de la página como se ve (`x`, `y`, `w`, `h`, origen arriba a la izquierda) pasada a
/// coordenadas de la página sin girar. `shown` es lo que se ve, ya sin girar.
pub(crate) fn to_page(view: &View, [x, y, w, h]: [f64; 4]) -> Rect {
    let [x0, y0, x1, y1] = view.shown;
    // Esquinas opuestas de la zona, ya en la página sin girar.
    let ((ax, ay), (bx, by)) = match view.turn {
        90 => ((x0 + y, y0 + x), (x0 + y + h, y0 + x + w)),
        180 => ((x1 - x, y0 + y), (x1 - x - w, y0 + y + h)),
        270 => ((x1 - y, y1 - x), (x1 - y - h, y1 - x - w)),
        _ => ((x0 + x, y1 - y), (x0 + x + w, y1 - y - h)),
    };
    [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)]
}

/// Ancho y alto de lo que se ve, como se ve.
pub(crate) fn viewer_size(view: &View) -> (f64, f64) {
    let [x0, y0, x1, y1] = view.shown;
    if view.turn % 180 == 0 {
        (x1 - x0, y1 - y0)
    } else {
        (y1 - y0, x1 - x0)
    }
}

/// La parte común de dos cajas, si no es vacía.
fn common(a: Rect, b: Rect) -> Option<Rect> {
    let r = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (r[2] > r[0] && r[3] > r[1]).then_some(r)
}

pub(crate) fn crop(
    job: &mut Job<'_>,
    input: &str,
    facts: &Facts,
    given: Option<&str>,
    (area, ranges, reference): (&Box2, Option<&str>, Option<u32>),
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    let password = facts.opening_password(given);
    let targets = overlay::selected_pages(ranges, facts.pages)?;
    let reference = reference.unwrap_or(targets[0]);
    if reference == 0 || reference > facts.pages {
        return Err(refuse(format!(
            "La página {reference} no existe: el PDF tiene {}.",
            facts.pages
        )));
    }
    let (objects, refs) = overlay::read(job, input, password)?;

    // La fracción de la página de referencia.
    let (_, page) = overlay::page(&objects, &refs, reference)?;
    let (width, height) = viewer_size(&overlay::view(&objects, reference, page)?);
    let [x, y, w, h] = [area.x, area.y, area.w, area.h].map(f64::from);
    if x < -SLACK || y < -SLACK || x + w > width + SLACK || y + h > height + SLACK {
        return Err(refuse("El área se sale de la página."));
    }
    let (fx, fy) = ((x / width).max(0.0), (y / height).max(0.0));
    let (fw, fh) = ((w / width).min(1.0 - fx), (h / height).min(1.0 - fy));

    let mut changes = Map::new();
    // qpdf ya separa el objeto de una página que aparece dos veces en el árbol (comprobado con
    // 12.4.2); por si no, una página que sale en otra posición, elegida o no, no se toca.
    for &number_of in &targets {
        job.ctx.check()?;
        let (object, page) = overlay::page(&objects, &refs, number_of)?;
        if refs.iter().filter(|&r| *r == object).count() > 1 {
            return Err(refuse(format!(
                "La página {number_of} comparte su estructura con otra: no se generó ninguna copia."
            )));
        }
        let view = overlay::view(&objects, number_of, page)?;
        let (width, height) = viewer_size(&view);
        let new = common(
            to_page(&view, [fx * width, fy * height, fw * width, fh * height]),
            view.shown,
        )
        .filter(|r| r[2] - r[0] >= MIN_SIDE - 1.0e-3 && r[3] - r[1] >= MIN_SIDE - 1.0e-3)
        .ok_or_else(|| {
            refuse(format!(
                "La página {number_of} es tan pequeña que el área quedaría de menos de 10 × 10 puntos: no se generó ninguna copia."
            ))
        })?;

        let mut dict = page.clone();
        let map = dict
            .as_object_mut()
            .ok_or_else(crate::objects::unreviewable)?;
        map.insert("/CropBox".to_owned(), array(new));
        for key in INNER_BOXES {
            let current = objects.get(page, key);
            if current.is_null() {
                continue;
            }
            let inside = overlay::rectangle(&objects, current)
                .and_then(|r| common(r, new))
                .unwrap_or(new);
            map.insert(key.to_owned(), array(inside));
        }
        changes.insert(format!("obj:{object}"), json!({ "value": dict }));
    }
    job.ctx.check()?;
    rewrite(job, input, password, objects.update(changes), &[], out)?;

    notices.push(HIDES.to_owned());
    Ok(Expected {
        password: password.map(str::to_owned),
        encrypted: facts.encrypted,
        needs_password: !facts.opens_without_password,
        same_as: Some(facts.protection.clone()),
    })
}
