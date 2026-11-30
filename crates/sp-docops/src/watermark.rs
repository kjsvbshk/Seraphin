//! Marca de agua: un texto o una imagen encima de las páginas, centrada o en mosaico.
//!
//! Va en el PDF de superposición (véase [`crate::overlay`]), así que el documento del usuario no
//! lo toca lopdf. La opacidad es un estado gráfico (`/ca` y `/CA`) y la imagen, un único objeto
//! que comparten todas las páginas.
//!
//! La imagen se lee con [`crate::picture`].

use std::path::Path;

use lopdf::{Stream, dictionary};
use sp_core::{ErrorCode, JobCtx, SpError, SpResult};

use crate::deliver::Expected;
use crate::inspect::Facts;
use crate::job::Job;
use crate::op::{Content, Ink, Layout, Watermark};
use crate::overlay::{
    Overlay, Reference, StampPage, TAGGED, VisibleBox, apply_overlay, selected_pages, visible_boxes,
};
use crate::picture::{self, Picture};
use crate::winansi;

/// Copias de la marca en una página, como mucho, en un mosaico.
const MAX_TILES: f32 = 3000.0;
const MAX_TEXT_CHARS: usize = 100;
/// Mitad del alto de las mayúsculas de Helvetica, para centrar el texto en vertical.
const HALF_CAP: f32 = 0.359;

fn refuse(why: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

/// Lo que ya está comprobado y listo antes de abrir el PDF.
pub(crate) struct Prepared {
    mark: Mark,
}

enum Mark {
    Text {
        encoded: Vec<u8>,
        size: f32,
        /// Color de relleno, `r g b`.
        rgb: [f32; 3],
    },
    Image {
        picture: Picture,
        /// Del 10 al 100 % del ancho visible.
        percent: f32,
    },
}

/// Comprueba las opciones y carga la imagen, si la hay. No abre el PDF.
///
/// # Errors
/// `Unsupported` (con un mensaje en español) si algún valor está fuera de rango, el texto no se
/// puede escribir, falta la imagen o no vale; `Io` si no se encuentra la imagen; `Cancelled`.
pub(crate) fn prepare(
    options: &Watermark,
    image: Option<&Path>,
    ctx: &JobCtx,
) -> SpResult<Prepared> {
    if options.angle != 0 && options.angle != 45 {
        return Err(refuse(
            "El ángulo de la marca de agua tiene que ser 0 o 45 grados.",
        ));
    }
    if !(10..=100).contains(&options.opacity) {
        return Err(refuse(
            "La opacidad de la marca de agua va del 10 al 100 %.",
        ));
    }
    let mark = match &options.content {
        Content::Text { text, size_pt, ink } => {
            if !(12.0..=200.0).contains(size_pt) {
                return Err(refuse("El tamaño del texto va de 12 a 200 puntos."));
            }
            let count = text.chars().count();
            if text.trim().is_empty() || count > MAX_TEXT_CHARS {
                return Err(refuse(format!(
                    "El texto de la marca de agua tiene que tener de 1 a {MAX_TEXT_CHARS} caracteres."
                )));
            }
            let encoded = winansi::encode(text).map_err(|bad| {
                refuse(format!(
                    "El texto tiene caracteres que la marca de agua no puede escribir: {}. Usa letras latinas, cifras y signos habituales, o una imagen.",
                    winansi::describe(&bad)
                ))
            })?;
            Mark::Text {
                encoded,
                size: *size_pt,
                rgb: rgb(*ink),
            }
        }
        Content::Image { width_percent } => {
            if !(10..=100).contains(width_percent) {
                return Err(refuse(
                    "El ancho de la imagen va del 10 al 100 % del ancho de la página.",
                ));
            }
            let path = image.ok_or_else(|| refuse("Elige la imagen de la marca de agua."))?;
            Mark::Image {
                picture: picture::load(
                    &picture::inspect(
                        path,
                        "No se encuentra el archivo de la imagen de la marca de agua.",
                    )?,
                    ctx,
                )?,
                percent: f32::from(*width_percent),
            }
        }
    };
    Ok(Prepared { mark })
}

fn rgb(ink: Ink) -> [f32; 3] {
    match ink {
        Ink::Gray => [0.5, 0.5, 0.5],
        Ink::Black => [0.0, 0.0, 0.0],
        Ink::Red => [0.8, 0.1, 0.1],
        // #722f38
        Ink::Wine => [114.0 / 255.0, 47.0 / 255.0, 56.0 / 255.0],
    }
}

// --- Colocar la marca --------------------------------------------------------------------------

/// Cómo mide un ejemplar en una página.
type SizeOf = Box<dyn Fn(&VisibleBox) -> Item>;

/// Un ejemplar de la marca, centrado en el origen. Se dibuja con el formulario `/Fm0`, que está
/// una sola vez en los recursos compartidos.
struct Item {
    width: f32,
    height: f32,
    /// Escala previa a invocar el formulario (el de una imagen mide 1×1).
    place: String,
}

impl Item {
    /// Cómo se dibuja un ejemplar.
    fn draw(&self) -> String {
        format!("q {} /Fm0 Do Q", self.place)
    }
}

/// Lo que dibuja la marca en una página de `page.width` × `page.height` puntos.
fn content(item: &Item, options: &Watermark, page: &VisibleBox) -> String {
    let (cx, cy) = (page.width / 2.0, page.height / 2.0);
    let mut out = format!("q /GS0 gs 1 0 0 1 {cx:.4} {cy:.4} cm ");
    if options.angle == 45 {
        out.push_str("0.70710678 0.70710678 -0.70710678 0.70710678 0 0 cm ");
    }
    match options.layout {
        Layout::Center => out.push_str(&item.draw()),
        Layout::Tile => {
            // Una retícula que cubre la diagonal de la página, con las filas alternas
            // desplazadas media celda.
            let reach = page.width.hypot(page.height) / 2.0;
            let gap = (item.height * 0.75).max(24.0);
            let (mut step_x, mut step_y) = (item.width + gap, item.height + gap);
            let count = (2.0 * reach + item.width) / step_x * (2.0 * reach + item.height) / step_y;
            if count > MAX_TILES {
                let more = (count / MAX_TILES).sqrt();
                step_x *= more;
                step_y *= more;
            }
            let rows = ((reach + item.height) / step_y).ceil() as i32;
            let columns = ((reach + item.width) / step_x).ceil() as i32;
            for row in -rows..=rows {
                let shift = if row % 2 == 0 { 0.0 } else { step_x / 2.0 };
                let y = row as f32 * step_y;
                for column in -columns..=columns {
                    let x = column as f32 * step_x + shift;
                    out.push_str(&format!("q 1 0 0 1 {x:.4} {y:.4} cm {} Q ", item.draw()));
                }
            }
        }
    }
    out.push_str(" Q");
    out
}

/// Pone la marca en las páginas pedidas. Conserva la protección de la entrada.
///
/// # Errors
/// `InvalidOutput` si no se puede leer la estructura; `Unsupported` si una página no tiene zona
/// visible o su giro o escala no valen; los de [`apply_overlay`].
pub(crate) fn watermark(
    job: &mut Job<'_>,
    input: &str,
    facts: &Facts,
    given: Option<&str>,
    (options, prepared): (&Watermark, Prepared),
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    let password = facts.opening_password(given);
    let targets = selected_pages(options.pages.as_deref(), facts.pages)?;
    let boxes = visible_boxes(job, input, password, &targets, Reference::Trim)?;

    let mut overlay = Overlay::new();
    let opacity = f32::from(options.opacity) / 100.0;
    overlay.resources.set(
        "ExtGState",
        dictionary! { "GS0" => dictionary! {
            "Type" => "ExtGState", "ca" => opacity, "CA" => opacity,
        } },
    );

    // El tamaño de un ejemplar depende del ancho de cada página solo en las imágenes. Lo que se
    // dibuja es un formulario que todas las copias (y páginas) invocan.
    let (form, make): (Stream, SizeOf) = match prepared.mark {
        Mark::Text {
            encoded,
            size,
            rgb: [r, g, b],
        } => {
            let font = overlay.doc.add_object(winansi::font());
            let width = winansi::width(&encoded, size);
            let body = format!(
                "BT /F0 {size} Tf {r:.4} {g:.4} {b:.4} rg {:.4} {:.4} Td {} Tj ET",
                -width / 2.0,
                -HALF_CAP * size,
                winansi::hex_string(&encoded)
            );
            let reach = width / 2.0 + size;
            let dict = dictionary! {
                "Type" => "XObject",
                "Subtype" => "Form",
                "BBox" => vec![(-reach).into(), (-size).into(), reach.into(), size.into()],
                "Resources" => dictionary! { "Font" => dictionary! { "F0" => font } },
            };
            let item = move |_: &VisibleBox| Item {
                width,
                height: size,
                place: String::new(),
            };
            (Stream::new(dict, body.into_bytes()), Box::new(item))
        }
        Mark::Image { picture, percent } => {
            let ratio = picture.height as f32 / picture.width as f32;
            let image = picture::add(&mut overlay, picture);
            let dict = dictionary! {
                "Type" => "XObject",
                "Subtype" => "Form",
                "BBox" => vec![(-0.5_f32).into(), (-0.5_f32).into(), 0.5_f32.into(), 0.5_f32.into()],
                "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image } },
            };
            let body = "q 1 0 0 1 -0.5 -0.5 cm /Im0 Do Q".as_bytes().to_vec();
            let item = move |page: &VisibleBox| {
                let width = page.width * percent / 100.0;
                let height = width * ratio;
                Item {
                    width,
                    height,
                    place: format!("{width:.4} 0 0 {height:.4} 0 0 cm"),
                }
            };
            (Stream::new(dict, body), Box::new(item))
        }
    };
    let form = overlay.doc.add_object(form);
    overlay
        .resources
        .set("XObject", dictionary! { "Fm0" => form });
    let stamps: Vec<StampPage> = boxes
        .pages
        .iter()
        .map(|page| StampPage {
            target: page.page,
            content: content(&make(page), options, page).into_bytes(),
        })
        .collect();
    job.ctx.check()?;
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
