//! Numerar páginas: negro, Helvetica de 12 puntos, en una de seis posiciones.

use std::path::Path;

use sp_core::{ErrorCode, SpError, SpResult};

use crate::deliver::Expected;
use crate::inspect::Facts;
use crate::job::Job;
use crate::op::{Format, Margin, PageNumbers, Position};
use crate::overlay::{
    Overlay, Reference, StampPage, TAGGED, apply_overlay, selected_pages, visible_boxes,
};
use crate::winansi;

const SIZE: f32 = 12.0;
/// Alto de las mayúsculas y las cifras de Helvetica: hasta ahí llega el texto sobre su línea base.
const CAP_HEIGHT: f32 = SIZE * 0.718;

fn refuse(why: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

pub(crate) fn number_pages(
    job: &mut Job<'_>,
    input: &str,
    facts: &Facts,
    given: Option<&str>,
    options: &PageNumbers,
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    let password = facts.opening_password(given);
    let targets = selected_pages(options.pages.as_deref(), facts.pages)?;
    // El último número que se pone.
    let last = u32::try_from(targets.len() - 1)
        .ok()
        .and_then(|more| options.start.checked_add(more))
        .ok_or_else(|| refuse("El primer número es demasiado grande."))?;
    let boxes = visible_boxes(job, input, password, &targets, Reference::Trim)?;

    let margin = match options.margin {
        Margin::Small => 10.0,
        Margin::Medium => 30.0,
        Margin::Large => 60.0,
    };
    let mut stamps = Vec::with_capacity(targets.len());
    for (number, page) in (options.start..=last).zip(&boxes.pages) {
        let label = match options.format {
            Format::Number => number.to_string(),
            Format::OfTotal => format!("{number} de {last}"),
        };
        // Cifras, espacios y «de»: siempre se pueden escribir.
        let text = winansi::encode(&label).map_err(|_| {
            SpError::with_detail(ErrorCode::EngineFailed, "número fuera de la codificación")
        })?;
        let width = winansi::width(&text, SIZE);
        let x = match options.position {
            Position::TopLeft | Position::BottomLeft => margin,
            Position::TopRight | Position::BottomRight => page.width - margin - width,
            Position::TopCenter | Position::BottomCenter => (page.width - width) / 2.0,
        };
        let y = match options.position {
            Position::BottomLeft | Position::BottomCenter | Position::BottomRight => margin,
            _ => page.height - margin - CAP_HEIGHT,
        };
        if x < 0.0 || x + width > page.width || y < 0.0 || y + CAP_HEIGHT > page.height {
            return Err(refuse(format!(
                "La página {} es demasiado pequeña para el número con ese margen: no se generó ninguna copia.",
                page.page
            )));
        }
        let content = format!(
            "BT /F0 {SIZE} Tf 0 g {x:.4} {y:.4} Td {} Tj ET",
            winansi::hex_string(&text)
        );
        stamps.push(StampPage {
            target: page.page,
            content: content.into_bytes(),
        });
    }

    let mut overlay = Overlay::new();
    let font = overlay.doc.add_object(winansi::font());
    overlay
        .resources
        .set("Font", lopdf::dictionary! { "F0" => font });
    apply_overlay(job, input, password, &boxes, overlay, &stamps, out)?;

    if boxes.tagged {
        notices.push(TAGGED.to_owned());
    }
    Ok(Expected {
        password: password.map(str::to_owned),
        encrypted: facts.encrypted,
        needs_password: !facts.opens_without_password,
        same_as: Some(facts.protection.clone()),
    })
}
