//! Motor de imágenes: imágenes → PDF y PDF → JPG/PNG (páginas o imágenes incrustadas).

use super::heif::Heif;
use crate::{Availability, ConversionEngine, ConvertRequest, EngineId, Format};
use serde::Deserialize;
use sp_core::{ErrorCode, JobCtx, OutputTarget, SpError, SpResult, TempWorkspace, create_output};
use sp_pdf::{ImageFormat, ImageToPdfOptions, PdfService};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SOURCES: [Format; 6] = [
    Format::Jpg,
    Format::Png,
    Format::Gif,
    Format::Bmp,
    Format::Tiff,
    Format::Webp,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Pages,
    Extract,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
struct PdfToImageOptions {
    mode: Mode,
    dpi: u32,
    password: Option<String>,
}

impl Default for PdfToImageOptions {
    fn default() -> Self {
        Self {
            mode: Mode::Pages,
            dpi: 150,
            password: None,
        }
    }
}

/// Motor de imágenes ↔ PDF sobre PDFium y la crate `image`.
pub struct ImageEngine {
    pdf: Arc<PdfService>,
    /// libheif cargada dinámicamente; `None` si falta `heif.dll` (HEIC deja de soportarse).
    heif: Option<Heif>,
}

impl ImageEngine {
    /// Busca libheif en `<carpeta del ejecutable>/libheif/` (diseño del instalador).
    pub fn new(pdf: Arc<PdfService>) -> Self {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|p| p.join("libheif")));
        match dir {
            Some(dir) => Self::with_libheif_dir(pdf, &dir),
            None => Self { pdf, heif: None },
        }
    }

    /// Como [`new`](Self::new) con la carpeta de `heif.dll` y `libde265.dll` explícita.
    pub fn with_libheif_dir(pdf: Arc<PdfService>, dir: &Path) -> Self {
        Self {
            pdf,
            heif: Heif::load(dir),
        }
    }
}

fn unsupported(detail: &str) -> SpError {
    SpError::with_detail(ErrorCode::Unsupported, detail)
}

/// Opciones: `null` o ausentes valen los valores por defecto.
fn parse_options<T: serde::de::DeserializeOwned + Default>(v: &serde_json::Value) -> SpResult<T> {
    if v.is_null() {
        return Ok(T::default());
    }
    T::deserialize(v).map_err(|e| unsupported(&format!("opciones: {e}")))
}

impl ConversionEngine for ImageEngine {
    fn id(&self) -> EngineId {
        EngineId::Image
    }

    fn supports(&self, from: Format, to: Format) -> bool {
        (SOURCES.contains(&from) && to == Format::Pdf)
            || (from == Format::Heic && to == Format::Pdf)
            || (from == Format::Pdf && matches!(to, Format::Jpg | Format::Png))
    }

    fn probe(&self) -> Availability {
        Availability::Ready
    }

    /// HEIC → PDF exige libheif; el resto de pares, solo el motor.
    fn probe_pair(&self, from: Format, to: Format) -> Availability {
        if from == Format::Heic && to == Format::Pdf && self.heif.is_none() {
            return Availability::Missing("libheif".into());
        }
        self.probe()
    }

    fn convert(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>> {
        ctx.check()?;
        match (req.from, req.to) {
            (from, Format::Pdf) if SOURCES.contains(&from) || from == Format::Heic => {
                self.images_to_pdf(req, ctx)
            }
            (Format::Pdf, Format::Jpg) => self.pdf_to_images(req, ctx, ImageFormat::Jpg),
            (Format::Pdf, Format::Png) => self.pdf_to_images(req, ctx, ImageFormat::Png),
            _ => Err(unsupported(
                "conversión no soportada por el motor de imágenes",
            )),
        }
    }
}

impl ImageEngine {
    fn images_to_pdf(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>> {
        let opts: ImageToPdfOptions = parse_options(&req.options)?;
        // `options.inputs` (ver `ConvertRunner`): varias imágenes en un solo PDF.
        let inputs: Vec<PathBuf> = match req.options.get("inputs") {
            Some(serde_json::Value::Array(list)) if !list.is_empty() => list
                .iter()
                .map(|v| v.as_str().map(PathBuf::from))
                .collect::<Option<_>>()
                .ok_or_else(|| unsupported("options.inputs"))?,
            _ => vec![req.input.clone()],
        };
        // Los HEIC se decodifican con libheif a PNG temporales; el resto sigue la ruta normal.
        let mut tmp = None;
        let decoded = self.decode_heic_inputs(&inputs, &mut tmp, ctx)?;
        // El PDF se arma en memoria; el archivo de salida se reserva (de forma atómica) justo
        // antes de escribir, así una conversión fallida no deja nada y dos conversiones
        // simultáneas nunca comparten nombre.
        let bytes = self
            .pdf
            .images_to_pdf_bytes(&decoded, &opts, &|done, total| {
                ctx.check()?;
                ctx.progress(done as f32 / total.max(1) as f32, "creando PDF");
                Ok(())
            })?;
        ctx.check()?;
        let out = write_new(&inputs[0], "-convertido", "pdf", &req.output, &bytes)?;
        Ok(vec![out])
    }

    /// Sustituye cada `.heic` por un PNG temporal en `tmp` (se crea al primer HEIC).
    fn decode_heic_inputs(
        &self,
        inputs: &[PathBuf],
        tmp: &mut Option<TempWorkspace>,
        ctx: &JobCtx,
    ) -> SpResult<Vec<PathBuf>> {
        let mut out = Vec::with_capacity(inputs.len());
        for (i, path) in inputs.iter().enumerate() {
            if Format::from_path(path) != Some(Format::Heic) {
                out.push(path.clone());
                continue;
            }
            ctx.check()?;
            let heif = self
                .heif
                .as_ref()
                .ok_or_else(|| unsupported("libheif no está instalada"))?;
            ctx.progress(0.0, "decodificando HEIC");
            let rgb = heif.decode_file(path)?;
            if tmp.is_none() {
                *tmp = Some(TempWorkspace::new("sp-heic")?);
            }
            let dir = tmp
                .as_ref()
                .map_or_else(PathBuf::new, |t| t.path().to_path_buf());
            let png = dir.join(format!("heic-{i}.png"));
            rgb.save_with_format(&png, ::image::ImageFormat::Png)
                .map_err(|e| SpError::with_detail(ErrorCode::EngineFailed, e.to_string()))?;
            out.push(png);
        }
        Ok(out)
    }

    fn pdf_to_images(
        &self,
        req: &ConvertRequest,
        ctx: &JobCtx,
        format: ImageFormat,
    ) -> SpResult<Vec<PathBuf>> {
        let opts: PdfToImageOptions = parse_options(&req.options)?;
        if !(36..=1200).contains(&opts.dpi) {
            return Err(unsupported("options.dpi fuera de rango (36–1200)"));
        }
        let doc = self.pdf.open(&req.input, opts.password.as_deref())?;
        let mut produced = Vec::new();
        let res = match opts.mode {
            Mode::Pages => self.pages(req, ctx, &doc, opts.dpi, format, &mut produced),
            Mode::Extract => self.extract(req, ctx, &doc, format, &mut produced),
        };
        if let Err(e) = res {
            for p in &produced {
                let _ = std::fs::remove_file(p);
            }
            return Err(e);
        }
        Ok(produced)
    }

    fn pages(
        &self,
        req: &ConvertRequest,
        ctx: &JobCtx,
        doc: &sp_pdf::PdfDoc<'_>,
        dpi: u32,
        format: ImageFormat,
        produced: &mut Vec<PathBuf>,
    ) -> SpResult<()> {
        let total = doc.page_count();
        if total == 0 {
            return Err(SpError::new(ErrorCode::NoPages));
        }
        for i in 0..total {
            ctx.check()?;
            ctx.progress(i as f32 / total as f32, "renderizando páginas");
            let (w_pt, _) = doc.page_size_pt(i);
            let width_px = (w_pt * dpi as f32 / 72.0).round().max(1.0) as u32;
            // Se renderiza antes de reservar el nombre: un fallo no deja archivos.
            let mut bytes = Vec::new();
            doc.render_page_to_writer(i, width_px, &mut bytes, format)?;
            let out = write_new(
                &req.input,
                &format!("-pagina-{}", i + 1),
                format.extension(),
                &req.output,
                &bytes,
            )?;
            produced.push(out);
        }
        Ok(())
    }

    fn extract(
        &self,
        req: &ConvertRequest,
        ctx: &JobCtx,
        doc: &sp_pdf::PdfDoc<'_>,
        format: ImageFormat,
        produced: &mut Vec<PathBuf>,
    ) -> SpResult<()> {
        let tmp = TempWorkspace::new("sp-img")?;
        let found = doc.extract_images_with(tmp.path(), format, &|page, total| {
            ctx.check()?;
            ctx.progress(
                page as f32 / total.max(1) as f32 * 0.9,
                "extrayendo imágenes",
            );
            Ok(())
        })?;
        if found.is_empty() {
            return Err(SpError::new(ErrorCode::NothingToExtract));
        }
        for (n, src) in found.iter().enumerate() {
            ctx.check()?;
            let (dst, mut file) = create_output(
                &req.input,
                &format!("-imagen-{}", n + 1),
                format.extension(),
                &req.output,
            )?;
            if let Err(e) = copy_into(src, &mut file) {
                drop(file);
                let _ = std::fs::remove_file(&dst);
                return Err(e);
            }
            produced.push(dst);
        }
        Ok(())
    }
}

/// Reserva de forma atómica un nombre libre (`create_output`) y escribe `bytes`; si la escritura
/// falla borra solo el archivo creado aquí.
fn write_new(
    input: &Path,
    suffix: &str,
    ext: &str,
    target: &OutputTarget,
    bytes: &[u8],
) -> SpResult<PathBuf> {
    let (path, mut file) = create_output(input, suffix, ext, target)?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.flush()) {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(e.into());
    }
    Ok(path)
}

/// Copia `src` en el manejador ya abierto `dst` (creado con `create_output`).
pub(super) fn copy_into(src: &Path, dst: &mut std::fs::File) -> SpResult<()> {
    let mut from = std::fs::File::open(src)?;
    std::io::copy(&mut from, dst)?;
    dst.flush()?;
    Ok(())
}
