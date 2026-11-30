//! Comprimir: recomprimir las imágenes ([`crate::images`]) y reescribir la estructura con qpdf.
//!
//! Es la única operación que reescribe objetos del documento del usuario, así que la copia solo se
//! entrega si, página a página, se ve como el original. Si lopdf no puede cargar el documento con
//! fidelidad, o la copia con las imágenes nuevas no se ve igual, se optimiza solo la estructura.
//!
//! Si lopdf no lo cargó o no se pudo medir ([`crate::usage`]), puede ser porque esté hecho para agotar la
//! memoria: entonces no se dibuja en este proceso. Tampoco hace falta, porque qpdf no cambia ningún
//! contenido y se le pide que conserve todos los recursos.
//! Si está cifrado, por el temporal pasan copias **sin cifrar**, que se borran en cuanto se usan.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use image::RgbaImage;
use sp_core::{ErrorCode, JobCtx, SpError, SpResult};
use sp_organize::path_text;
use sp_pdf::{LayeredPdf, PdfService};

use crate::deliver::Expected;
use crate::images;
use crate::inspect::Facts;
use crate::job::{Job, password_arg};
use crate::op::Level;

const STRUCTURE_ONLY: &str = "Solo se pudo optimizar la estructura; las imágenes quedan igual.";
const ALREADY: &str = "Este PDF ya está bien comprimido: no se generó ninguna copia.";
const UNMEASURED: &str = "No se generó ninguna copia: no se pudo medir a qué tamaño se ven \
                          algunas imágenes, así que quedan igual, y sin tocarlas el PDF apenas \
                          se reduce.";
const UNTOUCHED: &str = "No se generó ninguna copia: las imágenes de este PDF no se pueden \
                         recomprimir sin riesgo y optimizando solo la estructura apenas se reduce.";
const TOO_LARGE: &str = "No se generó ninguna copia: algunas imágenes son demasiado grandes para \
                         recomprimirlas (más de 16 megapíxeles) y sin tocarlas el PDF apenas se \
                         reduce.";
const LARGE_KEPT: &str = "Algunas imágenes son demasiado grandes para recomprimirlas (más de 16 \
                          megapíxeles) y quedan igual.";
/// La copia tiene que ser al menos este tanto por ciento más pequeña.
const MIN_GAIN: u64 = 3;
/// Lado largo, en píxeles, al que se dibuja cada página para compararla.
const COMPARE_SIDE: f32 = 800.0;
/// Lado de los cuadros cuya media se compara.
const BLOCK: u32 = 8;
/// Diferencia de media que ya no es cosa de la compresión.
const TOLERANCE: u32 = 24;

/// La pasada de las imágenes.
struct Images {
    /// La copia sin cifrar con las nuevas, si cambió alguna.
    copy: Option<PathBuf>,
    /// Qué decir si al final no se gana bastante.
    refusal: &'static str,
    /// No se pudo cargar o medir: la copia no se dibuja ni se le quita nada.
    blind: bool,
}

/// La pasada en curso: qué se comprime y cómo se abre.
struct Source<'a> {
    input: &'a str,
    password: Option<&'a str>,
    facts: &'a Facts,
}

pub(crate) fn compress(
    job: &mut Job<'_>,
    pdfium: &PdfService,
    (input, facts, given): (&str, &Facts, Option<&str>),
    level: Level,
    out: &Path,
    notices: &mut Vec<String>,
) -> SpResult<Expected> {
    let password = facts.opening_password(given);
    let ctx = job.ctx;
    let mut compare = |out: &Path| same_look(pdfium, Path::new(input), out, password, ctx);
    let source = Source {
        input,
        password,
        facts,
    };
    deliverable(job, &source, level, out, notices, &mut compare)?;
    Ok(Expected {
        password: password.map(str::to_owned),
        encrypted: facts.encrypted,
        needs_password: !facts.opens_without_password,
        same_as: Some(facts.protection.clone()),
    })
}

/// Deja en `out` una copia que gane bastante y que `same_look` dé por igual al original.
fn deliverable(
    job: &mut Job<'_>,
    source: &Source<'_>,
    level: Level,
    out: &Path,
    notices: &mut Vec<String>,
    same_look: &mut dyn FnMut(&Path) -> SpResult<bool>,
) -> SpResult<()> {
    let mut images = rewrite_images(job, source, level, notices)?;
    let before = fs::metadata(source.input)?.len();
    let after = loop {
        job.ctx.progress(0.65, "optimizando");
        optimize(job, source, images.copy.as_deref(), images.blind, out)?;
        let after = fs::metadata(out)?.len();
        if after.saturating_mul(100) > before.saturating_mul(100 - MIN_GAIN) {
            return Err(SpError::with_user_detail(
                ErrorCode::Unsupported,
                images.refusal,
            ));
        }
        if images.blind || same_look(out)? {
            break after;
        }
        // Con las imágenes nuevas no se ve igual: se intenta sin tocarlas.
        let Some(copy) = images.copy.take() else {
            return Err(SpError::with_detail(
                ErrorCode::InvalidOutput,
                "la copia no se ve como el original",
            ));
        };
        fs::remove_file(copy)?;
        fs::remove_file(out)?;
        images.refusal = UNTOUCHED;
        notices.push(STRUCTURE_ONLY.to_owned());
    };
    if let Some(copy) = images.copy {
        // Si no se puede borrar, se va con el temporal.
        let _ = fs::remove_file(copy);
    }
    notices.push(format!(
        "De {} MB a {} MB.",
        megabytes(before),
        megabytes(after)
    ));
    Ok(())
}

/// Recomprime las imágenes en una copia sin cifrar. Si el documento no se puede reescribir con
/// fidelidad, no hay copia y se avisa.
fn rewrite_images(
    job: &mut Job<'_>,
    source: &Source<'_>,
    level: Level,
    notices: &mut Vec<String>,
) -> SpResult<Images> {
    let unchanged = |refusal| Images {
        copy: None,
        refusal,
        blind: false,
    };
    let plain = if source.facts.encrypted {
        let plain = job.work.path().join("claro.pdf");
        let mut args: Vec<String> = password_arg(source.password).into_iter().collect();
        args.extend(["--decrypt", source.input, path_text(&plain)?].map(str::to_owned));
        job.qpdf(&args)?;
        Some(plain)
    } else {
        None
    };
    let path = plain.as_deref().unwrap_or_else(|| Path::new(source.input));
    let loaded = LayeredPdf::load(path, usize::try_from(source.facts.pages).ok());
    if let Some(plain) = &plain {
        // Lleva el documento sin cifrar; si no se puede borrar, se va con el temporal.
        let _ = fs::remove_file(plain);
    }
    let mut pdf = match loaded {
        Ok(pdf) => pdf,
        Err(e) if e.code == ErrorCode::Io => return Err(e),
        Err(_) => {
            notices.push(STRUCTURE_ONLY.to_owned());
            return Ok(Images {
                blind: true,
                ..unchanged(UNTOUCHED)
            });
        }
    };
    let done = images::recompress(pdf.document_mut(), level, job.ctx)?;
    let refusal = if done.unmeasured {
        UNMEASURED
    } else if done.too_large {
        TOO_LARGE
    } else {
        ALREADY
    };
    if done.too_large {
        notices.push(LARGE_KEPT.to_owned());
    }
    if done.gave_up {
        notices.push(STRUCTURE_ONLY.to_owned());
    }
    if done.replaced == 0 {
        return Ok(Images {
            blind: done.gave_up,
            ..unchanged(refusal)
        });
    }
    job.ctx.check()?;
    let copy = job.work.path().join("imagenes.pdf");
    let mut file = BufWriter::new(File::create_new(&copy)?);
    pdf.save(&mut file)?;
    file.flush()?;
    Ok(Images {
        copy: Some(copy),
        refusal,
        blind: false,
    })
}

/// La pasada final de qpdf sobre la copia con las imágenes nuevas, o sobre el original.
fn optimize(
    job: &mut Job<'_>,
    source: &Source<'_>,
    copy: Option<&Path>,
    keep_resources: bool,
    out: &Path,
) -> SpResult<()> {
    let mut args = Vec::new();
    match copy {
        Some(copy) => args.push(path_text(copy)?.to_owned()),
        None => {
            args.extend(password_arg(source.password));
            args.push(source.input.to_owned());
        }
    }
    args.extend(
        [
            "--object-streams=generate",
            "--recompress-flate",
            "--compression-level=9",
        ]
        .map(str::to_owned),
    );
    let remove = if keep_resources { "no" } else { "auto" };
    args.push(format!("--remove-unreferenced-resources={remove}"));
    // La copia va sin cifrar: se le pone la protección del original.
    if copy.is_some() && source.facts.encrypted {
        args.push(format!("--copy-encryption={}", source.input));
        args.extend(
            source
                .password
                .map(|p| format!("--encryption-file-password={p}")),
        );
    }
    args.push(path_text(out)?.to_owned());
    job.qpdf(&args)?;
    Ok(())
}

/// `true` si las dos tienen las mismas páginas y, dibujadas, solo se diferencian en lo que cambia
/// una compresión.
fn same_look(
    pdfium: &PdfService,
    original: &Path,
    copy: &Path,
    password: Option<&str>,
    ctx: &JobCtx,
) -> SpResult<bool> {
    let original = pdfium.open(original, password)?;
    let Ok(copy) = pdfium.open(copy, password) else {
        return Ok(false);
    };
    let pages = original.page_count();
    if copy.page_count() != pages {
        return Ok(false);
    }
    for page in 0..pages {
        ctx.check()?;
        ctx.progress(0.7 + 0.2 * page as f32 / pages as f32, "comparando");
        let (width, height) = original.page_size_pt(page);
        let long = width.max(height);
        if copy.page_size_pt(page) != (width, height) || long <= 0.0 {
            return Ok(false);
        }
        let side = (width * COMPARE_SIDE / long).round().max(1.0) as u32;
        if !alike(
            &original.render_page(page, side)?,
            &copy.render_page(page, side)?,
        ) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Compara la media de cada cuadro: la compresión casi no la mueve; algo que falta, está corrido o
/// cambia de color, sí.
fn alike(a: &RgbaImage, b: &RgbaImage) -> bool {
    if a.dimensions() != b.dimensions() {
        return false;
    }
    let (width, height) = a.dimensions();
    (0..height).step_by(BLOCK as usize).all(|top| {
        (0..width).step_by(BLOCK as usize).all(|left| {
            let mut sums = [[0u32; 4]; 2];
            let mut count = 0;
            for y in top..(top + BLOCK).min(height) {
                for x in left..(left + BLOCK).min(width) {
                    for (sum, image) in sums.iter_mut().zip([a, b]) {
                        for (total, &v) in sum.iter_mut().zip(&image.get_pixel(x, y).0) {
                            *total += u32::from(v);
                        }
                    }
                    count += 1;
                }
            }
            sums[0]
                .iter()
                .zip(sums[1])
                .all(|(&x, y)| x.abs_diff(y) <= TOLERANCE * count)
        })
    })
}

/// Con coma decimal; con dos decimales por debajo de 1.
fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / f64::from(1u32 << 20);
    let decimals = if mb < 1.0 { 2 } else { 1 };
    format!("{mb:.decimals$}").replace('.', ",")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use image::Rgba;
    use image::codecs::jpeg::JpegEncoder;
    use lopdf::{Document, Object, Stream, dictionary};
    use sp_core::{CancelToken, TempWorkspace};
    use sp_organize::Qpdf;

    use super::*;
    use crate::inspect::inspect;

    fn qpdf() -> Option<Qpdf> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/qpdf/bin");
        let found = Qpdf::locate(&dir).ok();
        assert!(
            found.is_some() || std::env::var_os("SP_REQUIRE_QPDF").is_none_or(|v| v != "1"),
            "SP_REQUIRE_QPDF=1 y no hay vendor/qpdf/bin/qpdf.exe"
        );
        found
    }

    /// Una página con una foto grande, mucho relleno sin comprimir, o las dos cosas.
    fn sample(path: &Path, photo: bool, filler: bool) {
        let mut doc = Document::with_version("1.7");
        let tree = doc.new_object_id();
        let mut resources = dictionary! {};
        let mut content = String::new();
        if filler {
            content = "0 0 m 10 10 l S\n".repeat(40_000);
        }
        if photo {
            let pixels = image::RgbImage::from_fn(1500, 1500, |x, y| {
                image::Rgb([(x / 6) as u8, (y / 6) as u8, ((x * y) % 31) as u8])
            });
            let mut jpeg = Vec::new();
            JpegEncoder::new_with_quality(&mut jpeg, 96)
                .encode_image(&pixels)
                .unwrap();
            let dict = dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => 1500, "Height" => 1500,
                "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8, "Filter" => "DCTDecode",
            };
            let image = doc.add_object(Stream::new(dict, jpeg).with_compression(false));
            resources.set("XObject", dictionary! { "Im0" => image });
            content.push_str("q 300 0 0 300 0 0 cm /Im0 Do Q");
        }
        let content = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => tree, "Resources" => resources, "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
        });
        let pages: Vec<Object> = vec![page.into()];
        doc.objects.insert(
            tree,
            dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => pages }.into(),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
        doc.trailer.set("Root", catalog);
        doc.save(path).unwrap();
    }

    /// El resultado, los avisos y cuántas copias se compararon, con la comparación de `verdicts`.
    fn run(
        (photo, filler): (bool, bool),
        verdicts: &[bool],
    ) -> Option<(SpResult<()>, Vec<String>, Vec<u64>)> {
        let qpdf = qpdf()?;
        let tmp = tempfile::tempdir().unwrap();
        let input = tmp.path().join("a.pdf");
        sample(&input, photo, filler);
        let input = std::fs::canonicalize(input).unwrap();
        let ctx = JobCtx::for_test(CancelToken::new());
        let facts = inspect(&qpdf, &input, None, &ctx).unwrap();
        let mut job = Job {
            qpdf: &qpdf,
            ctx: &ctx,
            work: TempWorkspace::new("sp-docops").unwrap(),
            warned: false,
        };
        let out = job.work.path().join("salida.pdf");
        let source = Source {
            input: path_text(&input).unwrap(),
            password: None,
            facts: &facts,
        };
        let (mut notices, mut compared) = (Vec::new(), Vec::new());
        let mut verdicts = verdicts.iter();
        let result = deliverable(
            &mut job,
            &source,
            Level::Normal,
            &out,
            &mut notices,
            &mut |copy| {
                compared.push(fs::metadata(copy)?.len());
                Ok(*verdicts.next().unwrap())
            },
        );
        Some((result, notices, compared))
    }

    #[test]
    fn a_different_looking_copy_without_new_images_is_invalid_output() {
        let Some((result, notices, compared)) = run((false, true), &[false]) else {
            return;
        };
        assert_eq!(result.map_err(|e| e.code), Err(ErrorCode::InvalidOutput));
        assert!(notices.is_empty());
        assert_eq!(compared.len(), 1);
    }

    #[test]
    fn new_images_that_look_different_are_dropped() {
        let Some((result, notices, compared)) = run((true, true), &[false, true]) else {
            return;
        };
        assert_eq!(result, Ok(()));
        assert_eq!(notices.len(), 2, "{notices:?}");
        assert_eq!(notices[0], STRUCTURE_ONLY);
        // La segunda lleva la foto como estaba.
        assert!(compared[1] > compared[0], "{compared:?}");
    }

    #[test]
    fn still_different_without_new_images_is_invalid_output() {
        let Some((result, _, compared)) = run((true, true), &[false, false]) else {
            return;
        };
        assert_eq!(result.map_err(|e| e.code), Err(ErrorCode::InvalidOutput));
        assert_eq!(compared.len(), 2);
    }

    #[test]
    fn dropping_the_new_images_may_leave_nothing_to_gain() {
        let Some((result, _, compared)) = run((true, false), &[false]) else {
            return;
        };
        assert_eq!(
            result.map_err(|e| e.detail),
            Err(Some(UNTOUCHED.to_owned()))
        );
        assert_eq!(compared.len(), 1);
    }

    #[test]
    fn noise_is_accepted_and_a_missing_or_recoloured_detail_is_not() {
        let page = |f: &dyn Fn(u32, u32) -> [u8; 3]| {
            RgbaImage::from_fn(64, 64, |x, y| {
                let [r, g, b] = f(x, y);
                Rgba([r, g, b, 255])
            })
        };
        let original = page(&|x, _| if x < 32 { [200, 40, 40] } else { [255; 3] });
        let grainy = page(&|x, y| {
            let n = if (x + y) % 2 == 0 { 30 } else { 0 };
            if x < 32 {
                [185 + n, 25 + n, 25 + n]
            } else {
                [240 + n / 2; 3]
            }
        });
        let missing = page(&|_, _| [255; 3]);
        let swapped = page(&|x, _| if x < 32 { [40, 40, 200] } else { [255; 3] });
        let speck = page(&|x, y| match (x, y) {
            (40..44, 40..44) => [0; 3],
            _ if x < 32 => [200, 40, 40],
            _ => [255; 3],
        });

        assert!(alike(&original, &original));
        assert!(alike(&original, &grainy));
        for other in [&missing, &swapped, &speck] {
            assert!(!alike(&original, other));
        }
    }

    #[test]
    fn sizes_are_written_in_spanish() {
        assert_eq!(megabytes(13 << 20), "13,0");
        assert_eq!(megabytes(262_144), "0,25");
    }
}
