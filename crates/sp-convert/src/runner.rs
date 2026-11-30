use crate::archives::pages_preview;
use crate::{ConvertRequest, EngineMode, Expect, Format, PdfInspector, Registry, validate_output};
use sp_core::{
    ErrorCode, JobCtx, JobOutcome, JobRunner, JobSpec, OutputTarget, SpError, SpResult,
    TempWorkspace, create_output,
};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Runner de la herramienta de conversión: elige motor, convierte y valida.
pub struct ConvertRunner {
    pub(crate) registry: Arc<Registry>,
    pub(crate) pdf: Arc<dyn PdfInspector>,
}

impl ConvertRunner {
    pub fn new(registry: Arc<Registry>, pdf: Arc<dyn PdfInspector>) -> Self {
        Self { registry, pdf }
    }
}

fn expectation(to: Format, count: usize) -> Expect {
    match to {
        Format::Pdf => Expect::PdfPages(None),
        Format::Docx | Format::Xlsx | Format::Pptx => Expect::Ooxml,
        Format::Odt | Format::Ods | Format::Odp | Format::Epub => Expect::Odf,
        Format::Jpg
        | Format::Png
        | Format::Gif
        | Format::Bmp
        | Format::Tiff
        | Format::Webp
        | Format::Heic
        | Format::Avif
        | Format::Svg => Expect::Images(count),
        // Texto, HTML, formatos binarios antiguos…: al menos no vacío.
        _ => Expect::NonEmpty,
    }
}

fn unsupported(detail: &str) -> SpError {
    SpError::with_detail(ErrorCode::Unsupported, detail)
}

impl JobRunner for ConvertRunner {
    fn run(&self, spec: &JobSpec, ctx: &JobCtx) -> SpResult<JobOutcome> {
        let to: Format = spec
            .options
            .get("to")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .ok_or_else(|| unsupported("options.to"))?;
        let mode: EngineMode = match spec.options.get("engine_mode") {
            None | Some(serde_json::Value::Null) => EngineMode::Auto,
            Some(v) => {
                serde_json::from_value(v.clone()).map_err(|_| unsupported("options.engine_mode"))?
            }
        };

        let merged = merged_inputs(spec, to);
        let inputs: &[PathBuf] = merged.as_deref().unwrap_or(&spec.inputs);
        // Un lote fusionado que incluye HEIC exige que ese par esté disponible (libheif) antes
        // de empezar, no a mitad de la creación del PDF.
        if merged.is_some() && spec.inputs.iter().any(|p| is_heic(p)) {
            self.registry.select(Format::Heic, to, mode)?;
        }

        let plan = Plan {
            spec,
            to,
            mode,
            inputs,
            merged: merged.is_some(),
        };
        let mut done = Done::default();
        if let Err(e) = self.convert_all(&plan, ctx, &mut done) {
            // Resultado parcial: lo que produjo esta tarea se borra (error, cancelación o límite).
            done.rollback();
            return Err(e);
        }
        ctx.progress(1.0, "listo");
        Ok(JobOutcome {
            outputs: done.outputs,
            engine: done.engines.first().cloned(),
            engines: done.engines,
            notices: done.notices,
        })
    }
}

/// Qué hay que convertir: spec ya interpretado.
pub(crate) struct Plan<'a> {
    pub(crate) spec: &'a JobSpec,
    pub(crate) to: Format,
    pub(crate) mode: EngineMode,
    pub(crate) inputs: &'a [PathBuf],
    pub(crate) merged: bool,
}

/// Lo producido hasta ahora por la tarea.
#[derive(Default)]
pub(crate) struct Done {
    pub(crate) outputs: Vec<PathBuf>,
    /// Motores usados, sin repetir y en orden de primer uso.
    pub(crate) engines: Vec<String>,
    /// Avisos para el usuario, sin repetir.
    pub(crate) notices: Vec<String>,
    /// Carpetas creadas por la tarea (se quitan, si quedan vacías, al deshacer).
    pub(crate) dirs: Vec<PathBuf>,
}

impl Done {
    pub(crate) fn notice(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !self.notices.contains(&text) {
            self.notices.push(text);
        }
    }

    /// Deshace lo producido: borra los archivos y después las carpetas creadas (si están vacías).
    fn rollback(&self) {
        for p in &self.outputs {
            let _ = std::fs::remove_file(p);
        }
        for d in self.dirs.iter().rev() {
            let _ = std::fs::remove_dir(d);
        }
    }
}

const PARTIAL: &str = "Formato con soporte parcial; revisa el resultado.";
const PREVIEW_USED: &str =
    "No se pudo convertir el contenido completo; se usó la vista previa guardada en el archivo.";

/// Destino de una conversión: qué archivo, hacia qué formato y dónde.
#[derive(Clone, Copy)]
pub(crate) struct Job<'a> {
    pub(crate) input: &'a Path,
    pub(crate) from: Format,
    pub(crate) to: Format,
    pub(crate) mode: EngineMode,
    pub(crate) options: &'a serde_json::Value,
    pub(crate) output: &'a OutputTarget,
}

fn is_stop(e: &SpError) -> bool {
    matches!(e.code, ErrorCode::Cancelled | ErrorCode::Timeout)
}

impl ConvertRunner {
    fn convert_all(&self, plan: &Plan<'_>, ctx: &JobCtx, done: &mut Done) -> SpResult<()> {
        let Plan {
            spec,
            to,
            mode,
            inputs,
            merged,
        } = *plan;
        let total = inputs.len().max(1) as f32;
        let options = merged_options(spec, merged);
        // El tiempo límite es por conversión: cada archivo (y cada entrada de un ZIP) tiene su
        // propio plazo; la tarea en conjunto no tiene plazo, pero sigue siendo cancelable.
        let per_file = ctx.timeout();
        let base = ctx.child_with_deadline(None);
        for (i, input) in inputs.iter().enumerate() {
            base.check()?;
            base.progress(i as f32 / total, "convirtiendo");
            let from = Format::from_path(input).ok_or_else(|| unsupported("formato de entrada"))?;
            if from == Format::Zip && to == Format::Pdf {
                self.convert_zip(plan, input, &base, per_file, done)?;
                continue;
            }
            let job = Job {
                input,
                from,
                to,
                mode,
                options: &options,
                output: &spec.output,
            };
            let file_ctx = base.child_with_deadline(per_file);
            file_ctx.check()?;
            self.convert_file(&job, &file_ctx, done)?;
        }
        // Una cancelación que llega justo al final también descarta el resultado.
        base.check()
    }

    /// Convierte un archivo con el motor que elija el registro. Añade los avisos de soporte
    /// parcial (HWP, Pages) y, si el motor no logra abrir un Pages, usa su vista previa.
    pub(crate) fn convert_file(
        &self,
        job: &Job<'_>,
        ctx: &JobCtx,
        done: &mut Done,
    ) -> SpResult<()> {
        let result = self.convert_engine(job, ctx, done);
        if job.to != Format::Pdf {
            return result;
        }
        match (job.from, result) {
            (Format::Hwp | Format::Pages, Ok(())) => {
                done.notice(PARTIAL);
                Ok(())
            }
            (Format::Pages, Err(e)) if !is_stop(&e) => {
                match self.pages_fallback(job, ctx, done) {
                    Ok(()) => {
                        done.notice(PREVIEW_USED);
                        done.notice(PARTIAL);
                        Ok(())
                    }
                    Err(f) if is_stop(&f) => Err(f),
                    // Se informa del fallo original, no del de la vista previa.
                    Err(_) => Err(e),
                }
            }
            (_, r) => r,
        }
    }

    fn convert_engine(&self, job: &Job<'_>, ctx: &JobCtx, done: &mut Done) -> SpResult<()> {
        let Job {
            input,
            mut from,
            to,
            mut mode,
            options,
            output,
        } = *job;
        if to == Format::Pdf && is_html_content(input) {
            if from.is_office() {
                // Un documento que en realidad es HTML (p. ej. un `.doc` guardado desde una web)
                // no se entrega a LibreOffice/Office, que descargan contenido remoto: va al
                // navegador integrado, que imprime sin red.
                from = Format::Html;
            } else if is_plain_text(from) && mode == EngineMode::Auto {
                // Un texto/CSV que empieza por «<» sigue siendo texto: lo imprime LibreOffice
                // con el filtro de texto forzado (no interpreta HTML ni pide nada). Office lo
                // abriría como HTML, así que en Automático no se le ofrece.
                mode = EngineMode::LibreOffice;
            }
        }
        let req = ConvertRequest {
            input: input.to_path_buf(),
            from,
            to,
            options: options.clone(),
            output: output.clone(),
        };
        let engine = self.registry.select(from, to, mode)?;
        let tag = |e: SpError| e.with_engine(engine.id().as_str());
        // Sin reintento automático con otro motor: la interfaz ofrece reintentar.
        let (produced, notices) = engine.convert_with_notices(&req, ctx).map_err(tag)?;
        if let Err(e) = validate_output(&produced, expectation(to, produced.len()), &*self.pdf) {
            for p in &produced {
                let _ = std::fs::remove_file(p);
            }
            return Err(tag(e));
        }
        let id = engine.id().as_str();
        if !done.engines.iter().any(|e| e == id) {
            done.engines.push(id.to_owned());
        }
        done.outputs.extend(produced);
        for n in notices {
            done.notice(n);
        }
        Ok(())
    }

    /// Respaldo de Pages: la vista previa incrustada (PDF tal cual, o JPG por el motor de
    /// imágenes).
    fn pages_fallback(&self, job: &Job<'_>, ctx: &JobCtx, done: &mut Done) -> SpResult<()> {
        ctx.check()?;
        let ws = TempWorkspace::new("sp-pages")?;
        let preview = pages_preview(job.input, ws.path())?;
        if Format::from_path(&preview) == Some(Format::Jpg) {
            // El PDF resultante debe quedar junto al .pages, no en el temporal.
            let target = match job.output {
                OutputTarget::NextToInput => OutputTarget::Folder(
                    job.input
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_default(),
                ),
                other => other.clone(),
            };
            let img = Job {
                input: &preview,
                from: Format::Jpg,
                output: &target,
                ..*job
            };
            return self.convert_engine(&img, ctx, done);
        }
        let (path, mut file) = create_output(job.input, "-convertido", "pdf", job.output)?;
        let copied = File::open(&preview)
            .map_err(SpError::from)
            .and_then(|mut src| std::io::copy(&mut src, &mut file).map_err(SpError::from));
        drop(file);
        let checked = copied.and_then(|_| {
            validate_output(
                std::slice::from_ref(&path),
                Expect::PdfPages(None),
                &*self.pdf,
            )
        });
        if let Err(e) = checked {
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        done.outputs.push(path);
        Ok(())
    }
}

/// Texto plano: aunque empiece por «<», se imprime como texto (nunca como página web).
fn is_plain_text(f: Format) -> bool {
    matches!(f, Format::Txt | Format::Csv | Format::Tsv)
}

fn is_html_content(path: &std::path::Path) -> bool {
    crate::looks_like_html(&crate::html_head(path))
}

fn is_heic(p: &std::path::Path) -> bool {
    Format::from_path(p) == Some(Format::Heic)
}

fn is_raster_image(f: Format) -> bool {
    matches!(
        f,
        Format::Jpg
            | Format::Png
            | Format::Gif
            | Format::Bmp
            | Format::Tiff
            | Format::Webp
            | Format::Heic
    )
}

/// Con entradas mixtas (no todas imágenes) no se fusiona: se convierte cada archivo por separado.
/// Imágenes → un solo PDF (`options.merge == true`): una única petición con la primera imagen
/// como entrada y todas en `options.inputs`. Devuelve esa primera imagen; `None` si no aplica.
fn merged_inputs(spec: &JobSpec, to: Format) -> Option<Vec<PathBuf>> {
    let merge = spec.options.get("merge").and_then(|v| v.as_bool()) == Some(true);
    let all_images = spec
        .inputs
        .iter()
        .all(|p| Format::from_path(p).is_some_and(is_raster_image));
    (merge && to == Format::Pdf && all_images && spec.inputs.len() > 1)
        .then(|| spec.inputs[..1].to_vec())
}

fn merged_options(spec: &JobSpec, merged: bool) -> serde_json::Value {
    let mut options = spec.options.clone();
    if merged && let Some(map) = options.as_object_mut() {
        map.insert("inputs".into(), serde_json::json!(spec.inputs));
    }
    options
}
