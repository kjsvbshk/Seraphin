//! Arnés del corpus de aceptación (`docs/examples/`, spec §2.1).
//!
//! Los PDF del corpus no se versionan: la carpeta lleva un manifiesto local (`manifest.toml`,
//! ver `sp_examples`) que da el papel de cada archivo (hoja de cálculo, presentación o documento
//! de Word). Sin manifiesto, se toman todos los `*.pdf` de la carpeta y el papel sale del nombre
//! (`*_xls.pdf`, `*_ppt.pdf`; el resto, Word).
//!
//! Convierte cada PDF por la misma vía que la app (`Registry` + `ConvertRunner` con
//! `ReflowEngine`), mide la salida contra una referencia independiente (el texto de página de
//! PDFium, ver [`text`]) y, si hay LibreOffice, hace la ida y vuelta Office → PDF con
//! `LibreOfficeEngine` a través del mismo registro.
//!
//! Umbrales (§2.1):
//! - Hoja de cálculo → xlsx: palabras ≥ 99 %; toda cifra de la página es una celda numérica de
//!   su hoja; ida y vuelta xlsx → PDF ≥ 99 % de palabras.
//! - Presentación → pptx: tantas diapositivas como páginas (16); ida y vuelta pptx → PDF con diferencia
//!   media por píxel < 6 % en cada página (render a 600 px de ancho).
//! - Documentos de Word → docx: palabras ≥ 99 % (sin cabeceras/pies repetidos ni marcas de lista);
//!   ningún párrafo suelto que sea un número de página; orden de lectura ≥ 0,95; ninguna celda de
//!   un solo carácter; tantas imágenes como el PDF; ida y vuelta docx → PDF con las mismas páginas
//!   (spec 2026-12-08). Informativos: desplazamiento de las palabras y diferencia visual, con los
//!   renders en `<salida>/visual`, y una segunda ida y vuelta con Word si tiene licencia.
//!
//! Sin LibreOffice, los umbrales de ida y vuelta quedan «saltados» (visibles en el informe y en
//! la salida de error) y no cuentan, salvo con `SP_REQUIRE_LIBREOFFICE=1`, que los da por fallidos.

pub mod measure;
pub mod ooxml;
pub mod text;

// Solo para la segunda ida y vuelta con Word (`register_word`), que existe únicamente en Windows.
#[cfg(windows)]
use sp_convert::{Availability, ConversionEngine};
use sp_convert::{ConvertRunner, EngineMode, Format, PdfInspector, ReflowEngine, Registry};
use sp_core::{
    CancelToken, ErrorCode, JobCtx, JobOutcome, JobRunner, JobSpec, OutputTarget, SpError, SpResult,
};
use sp_examples::{Manifest, Role};
#[cfg(windows)]
use sp_office::MsOfficeEngine;
use sp_office::{LibreOfficeEngine, locate_soffice};
use sp_pdf::PdfService;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use text::{Bag, Coverage, RefOptions, RefTok, coverage, number_key, reference};

/// Palabras conservadas mínimas (%).
pub const MIN_WORDS: f64 = 99.0;
/// Diferencia visual media máxima por página (fracción de 255 por canal).
pub const MAX_VISUAL_DIFF: f64 = 0.06;
/// Ancho de render para la diferencia visual.
pub const VISUAL_WIDTH: u32 = 600;
/// Proporción de páginas admitida en la ida y vuelta de Word: las mismas (spec 2026-12-08 §3).
pub const PAGE_RATIO: (f64, f64) = (1.0, 1.0);
/// Orden de lectura mínimo del docx frente al geométrico del PDF (spec 2026-12-08 §6.2).
pub const MIN_ORDER: f64 = 0.95;
/// Tiempo límite de cada conversión (el documento largo tarda en LibreOffice).
const TIMEOUT_SEC: u64 = 900;

/// Configuración del arnés.
#[derive(Debug, Clone)]
pub struct Config {
    pub examples: PathBuf,
    pub out: PathBuf,
    pub pdfium_dir: PathBuf,
    /// `soffice.com`; `None` salta las idas y vueltas.
    pub soffice: Option<PathBuf>,
    /// Sin LibreOffice, los umbrales de ida y vuelta cuentan como fallidos.
    pub require_libreoffice: bool,
    /// Escribe en stderr las palabras que faltan de cada archivo (depuración; nunca al informe).
    pub verbose: bool,
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

impl Config {
    /// PDFium en `SP_PDFIUM_DIR` o `vendor/pdfium/bin`; LibreOffice en
    /// `SP_BUNDLE_RESOURCES/libreoffice` o `vendor/libreoffice` (y si no, el del sistema).
    pub fn new(examples: impl Into<PathBuf>, out: impl Into<PathBuf>) -> Self {
        let root = workspace_root();
        let pdfium_dir = std::env::var_os("SP_PDFIUM_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("vendor/pdfium/bin"));
        let resources = std::env::var_os("SP_BUNDLE_RESOURCES")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("vendor"));
        Self {
            examples: examples.into(),
            out: out.into(),
            pdfium_dir,
            soffice: locate_soffice(Some(&resources)),
            require_libreoffice: std::env::var_os("SP_REQUIRE_LIBREOFFICE")
                .is_some_and(|v| v == "1"),
            verbose: std::env::var_os("SP_CORPUS_VERBOSE").is_some_and(|v| v == "1"),
        }
    }
}

/// Criterio de un PDF del corpus, por su papel en el manifiesto o, sin él, por su nombre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Excel,
    Slides,
    Word,
}

impl Kind {
    pub fn of(path: &Path) -> Self {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if stem.ends_with("_xls") {
            Self::Excel
        } else if stem.ends_with("_ppt") {
            Self::Slides
        } else {
            Self::Word
        }
    }

    /// Criterio del papel de un ejemplo del manifiesto.
    pub fn of_role(role: Role) -> Self {
        match role {
            Role::Spreadsheet => Self::Excel,
            Role::Presentation => Self::Slides,
            Role::Thesis | Role::Manual | Role::Cv1 | Role::Cv2 => Self::Word,
        }
    }

    /// Destinos: el de su criterio y, además, siempre docx.
    pub fn targets(self) -> &'static [Format] {
        match self {
            Self::Excel => &[Format::Xlsx, Format::Docx],
            Self::Slides => &[Format::Pptx, Format::Docx],
            Self::Word => &[Format::Docx],
        }
    }

    /// Destino cuyos umbrales se evalúan (el resto solo se informa).
    pub fn criterion(self) -> Format {
        match self {
            Self::Excel => Format::Xlsx,
            Self::Slides => Format::Pptx,
            Self::Word => Format::Docx,
        }
    }
}

/// Resultado de un umbral.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pass,
    Fail,
    /// No evaluado (sin LibreOffice).
    Skip,
}

impl Status {
    fn of(ok: bool) -> Self {
        if ok { Self::Pass } else { Self::Fail }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Pass => "OK",
            Self::Fail => "FALLA",
            Self::Skip => "saltado",
        }
    }
}

/// Un umbral evaluado.
#[derive(Debug, Clone)]
pub struct Check {
    pub file: String,
    pub what: &'static str,
    pub threshold: String,
    pub value: String,
    pub status: Status,
}

/// Diferencia visual de la ida y vuelta.
#[derive(Debug, Clone, Default)]
pub struct Visual {
    /// Por página (fracción).
    pub pages: Vec<f64>,
    /// Por página, la peor tesela de [`TILE`] px (informativo, no es umbral).
    pub tiles: Vec<f64>,
}

impl Visual {
    pub fn mean(&self) -> f64 {
        if self.pages.is_empty() {
            0.0
        } else {
            self.pages.iter().sum::<f64>() / self.pages.len() as f64
        }
    }

    pub fn max(&self) -> f64 {
        self.pages.iter().copied().fold(0.0, f64::max)
    }

    /// Página (desde 0) y valor de la peor tesela.
    pub fn worst_tile(&self) -> (usize, f64) {
        self.tiles
            .iter()
            .copied()
            .enumerate()
            .fold((0, 0.0), |acc, (i, t)| if t > acc.1 { (i, t) } else { acc })
    }
}

/// Una conversión PDF → Office y sus medidas.
#[derive(Debug, Clone)]
pub struct Conversion {
    pub to: Format,
    pub output: Option<PathBuf>,
    pub engine: Option<String>,
    pub notices: Vec<String>,
    pub error: Option<String>,
    pub seconds: f64,
    pub words: Option<Coverage>,
    /// Cifras de la página frente a las celdas numéricas (xlsx).
    pub numbers: Option<Numbers>,
    pub slides: Option<usize>,
    /// Párrafos del cuerpo que son solo un número de página (docx).
    pub loose_page_numbers: Option<usize>,
    /// Ida y vuelta Office → PDF.
    pub roundtrip: Option<Roundtrip>,
    /// Ida y vuelta con Word (docx), si hay Word con licencia.
    pub word_roundtrip: Option<Roundtrip>,
    /// Orden de lectura del docx frente al geométrico del PDF (0–1).
    pub order: Option<f64>,
    /// Celdas del docx con un solo carácter.
    pub single_cells: Option<usize>,
    /// Imágenes del PDF y del docx.
    pub images: Option<(usize, usize)>,
}

impl Conversion {
    /// Conversión hacia `to` aún sin resultado ni medidas.
    pub fn new(to: Format) -> Self {
        Self {
            to,
            output: None,
            engine: None,
            notices: Vec::new(),
            error: None,
            seconds: 0.0,
            words: None,
            numbers: None,
            slides: None,
            loose_page_numbers: None,
            roundtrip: None,
            word_roundtrip: None,
            order: None,
            single_cells: None,
            images: None,
        }
    }
}

/// Ida y vuelta Office → PDF (con LibreOffice o con Word).
#[derive(Debug, Clone, Default)]
pub struct Roundtrip {
    pub error: Option<String>,
    /// Desplazamiento de las palabras frente al original (pt): media de las medias por página y
    /// máximo (docx).
    pub positions: Option<(f32, f32)>,
    pub pages: usize,
    pub words: Option<Coverage>,
    pub visual: Option<Visual>,
}

/// Un PDF del corpus.
#[derive(Debug, Clone)]
pub struct FileReport {
    pub name: String,
    pub kind: Kind,
    pub pages: usize,
    pub conversions: Vec<Conversion>,
}

/// Informe completo.
#[derive(Debug, Clone)]
pub struct Report {
    pub files: Vec<FileReport>,
    pub checks: Vec<Check>,
    pub libreoffice: Option<PathBuf>,
    pub require_libreoffice: bool,
}

impl Report {
    /// Todos los umbrales evaluados se cumplen (y, si se exige LibreOffice, ninguno saltado).
    pub fn passed(&self) -> bool {
        !self.files.is_empty()
            && self.checks.iter().all(|c| match c.status {
                Status::Pass => true,
                Status::Fail => false,
                Status::Skip => !self.require_libreoffice,
            })
    }

    pub fn skipped(&self) -> usize {
        self.checks
            .iter()
            .filter(|c| c.status == Status::Skip)
            .count()
    }
}

fn pct(c: &Coverage) -> String {
    format!("{:.2} % ({}/{})", c.percent(), c.found, c.expected)
}

/// Cifras de la página frente a las celdas del libro (xlsx).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Numbers {
    /// Cifras de tabla esperadas como celda numérica.
    pub expected: usize,
    /// Las que lo son.
    pub found: usize,
    /// Cifras que van dentro de una frase real de una celda de texto (no cuentan).
    pub in_prose: usize,
    /// Las que faltan o quedaron como texto (depuración).
    pub missing: Vec<String>,
}

impl Numbers {
    fn add(&mut self, o: &Numbers) {
        self.expected += o.expected;
        self.found += o.found;
        self.in_prose += o.in_prose;
        self.missing.extend(o.missing.iter().cloned());
    }

    /// El umbral se cumple de verdad: hay cifras que comprobar, todas son celdas numéricas y las
    /// exentas por ir en una frase no superan a las comprobadas.
    pub fn passes(&self) -> bool {
        self.expected > 0 && self.found == self.expected && self.in_prose <= self.found
    }
}

/// Palabras con letras que necesita una celda de texto para ser una frase en la que puede ir
/// una cifra («OWASP Top 10», «Aplicación objetivo: OWASP WebGoat 2023.8»). Una fila de tabla
/// pegada en una sola celda («Crítica 4») no llega.
const PROSE_MIN_WORDS: usize = 2;

/// Cifras de una página (`page_ref`) frente a las celdas de su hoja. Cada cifra debe ser una
/// celda numérica (se consumen como multiconjunto). Solo queda exenta la que va dentro de una
/// frase real de una celda de texto: la celda tiene ≥ [`PROSE_MIN_WORDS`] palabras con letras,
/// contiene la cifra y también una palabra vecina de la cifra en la referencia (la anterior o la
/// siguiente de la misma página, aunque caiga en otra línea: texto partido en la celda); cada
/// aparición de la cifra en esa celda exime una sola vez.
pub fn check_numbers(page_ref: &[RefTok], numbers: &[f64], strings: &[String]) -> Numbers {
    let mut nums = Bag::default();
    for v in numbers {
        nums.add(number_key(*v));
    }
    // Por celda de texto que es frase: sus palabras y las cifras que aún pueden eximir.
    let mut prose: Vec<(Vec<String>, Vec<String>)> = strings
        .iter()
        .map(|s| text::words(s).collect::<Vec<_>>())
        .filter(|ws| {
            ws.iter()
                .filter(|w| w.chars().any(char::is_alphabetic))
                .count()
                >= PROSE_MIN_WORDS
        })
        .map(|ws| {
            let figures = ws.iter().filter(|w| w.starts_with('#')).cloned().collect();
            (ws, figures)
        })
        .collect();
    let mut out = Numbers::default();
    for (k, w) in page_ref.iter().enumerate() {
        if !w.key.starts_with('#') {
            continue;
        }
        if nums.take(&w.key) {
            out.expected += 1;
            out.found += 1;
            continue;
        }
        let neighbours: Vec<&str> = [k.checked_sub(1), Some(k + 1)]
            .into_iter()
            .flatten()
            .filter_map(|j| page_ref.get(j))
            .filter(|n| n.page == w.page && !n.key.starts_with('#'))
            .map(|n| n.key.as_str())
            .collect();
        let cell = prose.iter_mut().find(|(ws, figures)| {
            figures.contains(&w.key) && neighbours.iter().any(|n| ws.iter().any(|x| x == n))
        });
        match cell {
            Some((_, figures)) => {
                if let Some(pos) = figures.iter().position(|f| *f == w.key) {
                    figures.remove(pos);
                }
                out.in_prose += 1;
            }
            None => {
                out.expected += 1;
                out.missing.push(w.key.clone());
            }
        }
    }
    out
}

/// Prepara `dir`, quitando las salidas `*-convertido*` de una ejecución anterior (nada más).
fn prepare_dir(dir: &Path) -> SpResult<()> {
    std::fs::create_dir_all(dir)?;
    for e in std::fs::read_dir(dir)?.flatten() {
        let p = e.path();
        if p.is_file() && e.file_name().to_string_lossy().contains("-convertido") {
            std::fs::remove_file(&p)?;
        }
    }
    Ok(())
}

struct Harness {
    runner: ConvertRunner,
    pdf: Arc<PdfService>,
    has_libreoffice: bool,
    office_dir: PathBuf,
    roundtrip_dir: PathBuf,
    /// Renders original / resultado / diferencia de cada página (docx y pptx).
    visual_dir: PathBuf,
    /// Word con licencia: segunda ida y vuelta de los docx.
    has_word: bool,
    verbose: bool,
}

impl Harness {
    fn convert(
        &self,
        input: &Path,
        to: Format,
        mode: EngineMode,
        out: &Path,
    ) -> SpResult<JobOutcome> {
        let spec = JobSpec {
            tool: "convert".into(),
            inputs: vec![input.to_path_buf()],
            options: serde_json::json!({
                "to": to,
                "engine_mode": mode,
                "timeout_sec": TIMEOUT_SEC,
            }),
            output: OutputTarget::Folder(out.to_path_buf()),
        };
        // `JobCtx::for_test` es el único constructor público fuera de la cola: un contexto sin
        // cola que descarta el progreso, que es justo lo que necesita el arnés (sin interfaz). El
        // plazo se fija con `child_with_deadline`; el resto del comportamiento es el de producción.
        let ctx = JobCtx::for_test(CancelToken::new())
            .child_with_deadline(Some(Duration::from_secs(TIMEOUT_SEC)));
        self.runner.run(&spec, &ctx)
    }

    fn page_texts(&self, path: &Path) -> SpResult<Vec<String>> {
        let doc = self.pdf.open(path, None)?;
        (0..doc.page_count()).map(|i| doc.page_text(i)).collect()
    }

    fn debug_missing(&self, label: &str, c: &Coverage) {
        if self.verbose && !c.missing.is_empty() {
            eprintln!("  [{label}] faltan: {}", c.missing.join(" "));
        }
    }

    fn file(&self, path: &Path, kind: Kind) -> SpResult<FileReport> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let pages = self.page_texts(path)?;
        let mut report = FileReport {
            name: name.clone(),
            kind,
            pages: pages.len(),
            conversions: Vec::new(),
        };
        for &to in kind.targets() {
            eprintln!("{name} → {}…", to.extension());
            let c = self.conversion(path, &pages, to);
            report.conversions.push(c);
        }
        Ok(report)
    }

    fn conversion(&self, path: &Path, pages: &[String], to: Format) -> Conversion {
        let start = Instant::now();
        let mut c = Conversion::new(to);
        let outcome = match self.convert(path, to, EngineMode::Auto, &self.office_dir) {
            Ok(o) => o,
            Err(e) => {
                c.error = Some(describe(&e));
                return c;
            }
        };
        c.seconds = start.elapsed().as_secs_f64();
        c.engine = outcome.engine.clone();
        c.notices = outcome.notices.clone();
        let Some(out) = outcome.outputs.first().cloned() else {
            c.error = Some("sin salida".into());
            return c;
        };
        c.output = Some(out.clone());
        let label = format!(
            "{} → {}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            to.extension()
        );
        let refopts = RefOptions {
            drop_bands: to == Format::Docx,
            drop_list_markers: to == Format::Docx,
        };
        let (refw, _) = reference(pages, refopts);
        if let Err(e) = self.measure(path, &out, pages, &refw, &mut c) {
            c.error = Some(describe(&e));
            return c;
        }
        if let Some(w) = &c.words {
            self.debug_missing(&label, w);
        }
        if let Some(n) = &c.numbers
            && self.verbose
            && !n.missing.is_empty()
        {
            eprintln!("  [{label} cifras] faltan: {}", n.missing.join(" "));
        }
        if self.has_libreoffice {
            eprintln!("  ida y vuelta {} → pdf…", to.extension());
            let rt = self.roundtrip(path, &out, to, &refw, EngineMode::LibreOffice);
            if let Some(w) = &rt.words {
                self.debug_missing(&format!("{label} → pdf"), w);
            }
            c.roundtrip = Some(rt);
        }
        if self.has_word && to == Format::Docx {
            eprintln!("  ida y vuelta docx → pdf con Word…");
            c.word_roundtrip = Some(self.roundtrip(path, &out, to, &refw, EngineMode::MsOffice));
        }
        c
    }

    fn measure(
        &self,
        original: &Path,
        out: &Path,
        pages: &[String],
        refw: &[RefTok],
        c: &mut Conversion,
    ) -> SpResult<()> {
        let mut bag = Bag::default();
        match c.to {
            Format::Docx => {
                let paras = ooxml::docx_paragraphs(out)?;
                for p in &paras {
                    bag.add_text(&p.text);
                }
                c.loose_page_numbers = Some(
                    paras
                        .iter()
                        .filter(|p| !p.in_table && ooxml::is_page_number(&p.text))
                        .count(),
                );
                let doc = self.pdf.open(original, None)?;
                let mut reference = Vec::new();
                let mut pdf_images = 0;
                for i in 0..doc.page_count() {
                    reference.extend(measure::page_words(&doc, i)?.into_iter().map(|p| p.key));
                    pdf_images += doc.extract_page(i)?.images.len();
                }
                c.order = Some(measure::reading_order(
                    &reference,
                    &measure::docx_words(out)?,
                ));
                c.single_cells = Some(measure::single_letter_cells(out)?);
                c.images = Some((pdf_images, measure::image_count(out)?));
            }
            Format::Pptx => {
                let slides = ooxml::pptx_slides(out)?;
                for s in &slides {
                    bag.add_text(s);
                }
                c.slides = Some(slides.len());
            }
            Format::Xlsx => {
                let sheets = ooxml::xlsx_sheets(out)?;
                let mut numbers = Numbers::default();
                for (i, sheet) in sheets.iter().enumerate() {
                    for s in &sheet.strings {
                        bag.add_text(s);
                    }
                    for v in &sheet.numbers {
                        bag.add(number_key(*v));
                    }
                    // Cifras de la página i: deben ser celdas numéricas de la hoja i.
                    let (page_ref, _) = reference(
                        std::slice::from_ref(pages.get(i).unwrap_or(&String::new())),
                        RefOptions {
                            drop_bands: false,
                            drop_list_markers: false,
                        },
                    );
                    numbers.add(&check_numbers(&page_ref, &sheet.numbers, &sheet.strings));
                }
                if sheets.len() != pages.len() {
                    numbers.expected += 1;
                    numbers.missing.push(format!(
                        "{} hojas para {} páginas",
                        sheets.len(),
                        pages.len()
                    ));
                }
                c.numbers = Some(numbers);
                c.slides = Some(sheets.len());
            }
            other => {
                return Err(SpError::with_detail(
                    ErrorCode::Unsupported,
                    format!("destino {}", other.extension()),
                ));
            }
        }
        c.words = Some(coverage(refw, &mut bag));
        Ok(())
    }

    fn roundtrip(
        &self,
        original: &Path,
        office: &Path,
        to: Format,
        refw: &[RefTok],
        mode: EngineMode,
    ) -> Roundtrip {
        let mut rt = Roundtrip::default();
        let dir = if mode == EngineMode::MsOffice {
            self.roundtrip_dir.join("word")
        } else {
            self.roundtrip_dir.clone()
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            rt.error = Some(e.to_string());
            return rt;
        }
        let pdf = match self.convert(office, Format::Pdf, mode, &dir).and_then(|o| {
            o.outputs
                .first()
                .cloned()
                .ok_or_else(|| SpError::with_detail(ErrorCode::InvalidOutput, "sin salida"))
        }) {
            Ok(p) => p,
            Err(e) => {
                rt.error = Some(describe(&e));
                return rt;
            }
        };
        let texts = match self.page_texts(&pdf) {
            Ok(t) => t,
            Err(e) => {
                rt.error = Some(describe(&e));
                return rt;
            }
        };
        rt.pages = texts.len();
        let mut bag = Bag::default();
        for t in &texts {
            bag.add_text(t);
        }
        rt.words = Some(coverage(refw, &mut bag));
        if to == Format::Docx {
            match self.positions(original, &pdf) {
                Ok(p) => rt.positions = p,
                Err(e) => rt.error = Some(describe(&e)),
            }
        }
        if matches!(to, Format::Pptx | Format::Docx) {
            let tag = if mode == EngineMode::MsOffice {
                "word"
            } else {
                "lo"
            };
            match self.visual(original, &pdf, tag) {
                Ok(v) => rt.visual = Some(v),
                Err(e) => rt.error = Some(describe(&e)),
            }
        }
        rt
    }

    fn positions(&self, original: &Path, roundtrip: &Path) -> SpResult<Option<(f32, f32)>> {
        let a = self.pdf.open(original, None)?;
        let b = self.pdf.open(roundtrip, None)?;
        let pages = measure::word_positions(&a, &b)?;
        if self.verbose {
            eprintln!("  posición por página (media/máx. pt): {pages:?}");
        }
        let per_page: Vec<(f32, f32)> = pages.into_iter().flatten().collect();
        if per_page.is_empty() {
            return Ok(None);
        }
        let mean = per_page.iter().map(|p| p.0).sum::<f32>() / per_page.len() as f32;
        let max = per_page.iter().map(|p| p.1).fold(0.0, f32::max);
        Ok(Some((mean, max)))
    }

    fn visual(&self, original: &Path, roundtrip: &Path, tag: &str) -> SpResult<Visual> {
        let a = self.pdf.open(original, None)?;
        let b = self.pdf.open(roundtrip, None)?;
        let stem = original
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut v = Visual::default();
        for i in 0..a.page_count() {
            let (diff, tile) = if i < b.page_count() {
                let ia = a.render_page(i, VISUAL_WIDTH)?;
                let ib = b.render_page(i, VISUAL_WIDTH)?;
                save_visual(
                    &self.visual_dir,
                    &format!("{stem}-{tag}-p{}", i + 1),
                    &ia,
                    &ib,
                );
                (mean_abs_diff(&ia, &ib), worst_tile_diff(&ia, &ib, TILE))
            } else {
                (1.0, 1.0)
            };
            v.pages.push(diff);
            v.tiles.push(tile);
        }
        Ok(v)
    }
}

/// Lado (px) de las teselas de la métrica informativa de la peor zona.
pub const TILE: u32 = 30;

/// Guarda `<nombre>-original.png`, `-resultado.png` y `-diferencia.png` (gris: más oscuro, más
/// diferencia) en `dir`. Fallar al guardar no invalida la medida: se avisa en stderr.
fn save_visual(dir: &Path, name: &str, a: &image::RgbaImage, b: &image::RgbaImage) {
    let d = diff_map(a, b);
    let diff = image::GrayImage::from_fn(a.width(), a.height(), |x, y| {
        let v = d.get((y * a.width() + x) as usize).copied().unwrap_or(0.0);
        // Diferencia amplificada ×4 para que se vea.
        image::Luma([255 - ((v * 4.0).min(1.0) * 255.0) as u8])
    });
    let results = [
        a.save(dir.join(format!("{name}-original.png"))),
        b.save(dir.join(format!("{name}-resultado.png"))),
        diff.save(dir.join(format!("{name}-diferencia.png"))),
    ];
    for r in results {
        if let Err(e) = r {
            eprintln!("  no se pudo guardar el render {name}: {e}");
        }
    }
}

/// Diferencia por píxel (media de |Δ| en RGB / 255, sobre blanco) de `a` frente a `b`; si los
/// tamaños no coinciden, `b` se escala al de `a`.
fn diff_map(a: &image::RgbaImage, b: &image::RgbaImage) -> Vec<f64> {
    let resized;
    let b = if a.dimensions() == b.dimensions() {
        b
    } else {
        resized = image::imageops::resize(
            b,
            a.width(),
            a.height(),
            image::imageops::FilterType::Triangle,
        );
        &resized
    };
    let over_white = |p: &image::Rgba<u8>, ch: usize| {
        let alpha = f64::from(p[3]) / 255.0;
        f64::from(p[ch]) * alpha + 255.0 * (1.0 - alpha)
    };
    a.pixels()
        .zip(b.pixels())
        .map(|(pa, pb)| {
            (0..3)
                .map(|ch| (over_white(pa, ch) - over_white(pb, ch)).abs())
                .sum::<f64>()
                / 3.0
                / 255.0
        })
        .collect()
}

/// Diferencia media absoluta por píxel y canal RGB (0–1). Si los tamaños no coinciden, `b` se
/// escala al de `a`. Los píxeles se componen sobre blanco.
pub fn mean_abs_diff(a: &image::RgbaImage, b: &image::RgbaImage) -> f64 {
    let d = diff_map(a, b);
    if d.is_empty() {
        0.0
    } else {
        d.iter().sum::<f64>() / d.len() as f64
    }
}

/// La mayor diferencia media entre teselas de `tile`×`tile` px (las del borde, más pequeñas).
/// Informativa: señala un detalle mal colocado que la media de la página diluye.
pub fn worst_tile_diff(a: &image::RgbaImage, b: &image::RgbaImage, tile: u32) -> f64 {
    let d = diff_map(a, b);
    let (w, h) = (a.width() as usize, a.height() as usize);
    let t = tile.max(1) as usize;
    let mut worst: f64 = 0.0;
    for ty in (0..h).step_by(t) {
        for tx in (0..w).step_by(t) {
            let (mut sum, mut n) = (0.0, 0usize);
            for y in ty..(ty + t).min(h) {
                for x in tx..(tx + t).min(w) {
                    sum += d[y * w + x];
                    n += 1;
                }
            }
            if n > 0 {
                worst = worst.max(sum / n as f64);
            }
        }
    }
    worst
}

fn describe(e: &SpError) -> String {
    match &e.detail {
        Some(d) => format!("{:?}: {d}", e.code),
        None => format!("{:?}", e.code),
    }
}

/// La carpeta de salida no puede ser la de los ejemplos ni estar dentro de ella: los archivos
/// del usuario no se tocan y las salidas van aparte (p. ej. `target/corpus`).
///
/// # Errors
/// `Unsupported` si `out` es `examples` o está dentro; `Io` si no se puede resolver. No crea
/// nada (la comprobación va antes de escribir).
pub fn check_out_dir(examples: &Path, out: &Path) -> SpResult<()> {
    let ex = std::fs::canonicalize(examples)?;
    // `out` puede no existir aún: se resuelve el antepasado más cercano que exista.
    let abs = if out.is_absolute() {
        out.to_path_buf()
    } else {
        std::env::current_dir()?.join(out)
    };
    let mut base = abs.as_path();
    let mut rest: Vec<&std::ffi::OsStr> = Vec::new();
    while !base.exists() {
        let (Some(parent), Some(name)) = (base.parent(), base.file_name()) else {
            break;
        };
        rest.push(name);
        base = parent;
    }
    let mut o = std::fs::canonicalize(base)?;
    for name in rest.iter().rev() {
        o.push(name);
    }
    if o.starts_with(&ex) {
        return Err(SpError::with_detail(
            ErrorCode::Unsupported,
            "la carpeta de salida no puede estar dentro de la de ejemplos",
        ));
    }
    Ok(())
}

/// Registra Word para la segunda ida y vuelta de los docx si tiene licencia activa.
#[cfg(windows)]
fn register_word(registry: &mut Registry) -> bool {
    let word = MsOfficeEngine::detect(None).with_timeout(Duration::from_secs(TIMEOUT_SEC));
    let ready = word.probe() == Availability::Ready;
    if ready {
        registry.register(Arc::new(word));
    } else {
        eprintln!("AVISO: Word no disponible: los docx solo se comprueban con LibreOffice.");
    }
    ready
}

#[cfg(not(windows))]
fn register_word(_registry: &mut Registry) -> bool {
    false
}

/// Ejecuta el arnés sobre los PDF del manifiesto de `cfg.examples` (en el orden de los papeles)
/// o, sin manifiesto, sobre todos sus `*.pdf` (orden alfabético).
pub fn run(cfg: &Config) -> SpResult<Report> {
    check_out_dir(&cfg.examples, &cfg.out)?;
    let pdf = Arc::new(PdfService::new(&cfg.pdfium_dir)?);
    let mut registry = Registry::new();
    registry.register(Arc::new(
        ReflowEngine::new(Arc::clone(&pdf)).with_font_check(Arc::new(|family: &str| {
            sp_office::installed_fonts().has_family(family)
        })),
    ));
    registry.register(Arc::new(
        LibreOfficeEngine::new(cfg.soffice.clone()).with_timeout(Duration::from_secs(TIMEOUT_SEC)),
    ));
    let has_word = register_word(&mut registry);
    let inspector: Arc<dyn PdfInspector> = Arc::clone(&pdf) as Arc<dyn PdfInspector>;
    let runner = ConvertRunner::new(Arc::new(registry), inspector);
    let harness = Harness {
        runner,
        pdf,
        has_libreoffice: cfg.soffice.is_some(),
        office_dir: cfg.out.join("office"),
        roundtrip_dir: cfg.out.join("ida-vuelta"),
        visual_dir: cfg.out.join("visual"),
        has_word,
        verbose: cfg.verbose,
    };
    prepare_dir(&harness.office_dir)?;
    prepare_dir(&harness.roundtrip_dir)?;
    prepare_dir(&harness.visual_dir)?;
    if cfg.soffice.is_none() {
        eprintln!(
            "AVISO: LibreOffice no encontrado: se saltan las idas y vueltas (diferencia visual, \
             páginas, palabras tras xlsx → PDF)."
        );
    }

    let manifest =
        Manifest::load(&cfg.examples).map_err(|why| SpError::with_detail(ErrorCode::Io, why))?;
    let inputs: Vec<(PathBuf, Kind)> = match manifest {
        Some(m) => m
            .present()
            .into_iter()
            .map(|(role, path)| (path, Kind::of_role(role)))
            .collect(),
        None => {
            let mut all: Vec<PathBuf> = std::fs::read_dir(&cfg.examples)?
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                })
                .collect();
            all.sort();
            all.into_iter()
                .map(|p| {
                    let kind = Kind::of(&p);
                    (p, kind)
                })
                .collect()
        }
    };

    let mut files = Vec::new();
    for (input, kind) in &inputs {
        files.push(harness.file(input, *kind)?);
    }
    let checks = files.iter().flat_map(checks_for).collect();
    Ok(Report {
        files,
        checks,
        libreoffice: cfg.soffice.clone(),
        require_libreoffice: cfg.require_libreoffice,
    })
}

fn check(
    file: &str,
    what: &'static str,
    threshold: impl Into<String>,
    value: impl Into<String>,
    status: Status,
) -> Check {
    Check {
        file: file.to_owned(),
        what,
        threshold: threshold.into(),
        value: value.into(),
        status,
    }
}

/// Umbrales de §2.1 para el destino del criterio de cada archivo.
fn checks_for(f: &FileReport) -> Vec<Check> {
    let mut out = Vec::new();
    let file = f.name.as_str();
    let Some(c) = f.conversions.iter().find(|c| c.to == f.kind.criterion()) else {
        return out;
    };
    if let Some(e) = &c.error {
        out.push(check(
            file,
            "conversión",
            "sin error",
            e.clone(),
            Status::Fail,
        ));
        return out;
    }
    if let Some(w) = &c.words {
        out.push(check(
            file,
            "palabras",
            format!("≥ {MIN_WORDS} %"),
            pct(w),
            Status::of(w.percent() >= MIN_WORDS),
        ));
    }
    let rt = c.roundtrip.as_ref();
    let rt_error = rt.and_then(|r| r.error.clone());
    match f.kind {
        Kind::Excel => {
            if let Some(n) = &c.numbers {
                out.push(check(
                    file,
                    "cifras como número",
                    "todas, y al menos una; exentas ≤ comprobadas",
                    format!("{}/{} (+{} en frases)", n.found, n.expected, n.in_prose),
                    Status::of(n.passes()),
                ));
            }
            out.push(roundtrip_check(
                file,
                "palabras tras xlsx → PDF",
                format!("≥ {MIN_WORDS} %"),
                rt,
                rt_error,
                |r| r.words.as_ref().map(|w| (pct(w), w.percent() >= MIN_WORDS)),
            ));
        }
        Kind::Slides => {
            let n = c.slides.unwrap_or(0);
            out.push(check(
                file,
                "diapositivas",
                format!("= {} páginas", f.pages),
                n.to_string(),
                Status::of(n == f.pages),
            ));
            out.push(roundtrip_check(
                file,
                "diferencia visual por página",
                format!("< {:.0} % en todas", MAX_VISUAL_DIFF * 100.0),
                rt,
                rt_error,
                |r| {
                    r.visual.as_ref().map(|v| {
                        (
                            format!(
                                "media {:.2} %, máx. {:.2} % ({} págs.)",
                                v.mean() * 100.0,
                                v.max() * 100.0,
                                v.pages.len()
                            ),
                            !v.pages.is_empty() && v.max() < MAX_VISUAL_DIFF,
                        )
                    })
                },
            ));
        }
        Kind::Word => {
            let loose = c.loose_page_numbers.unwrap_or(0);
            out.push(check(
                file,
                "números de página sueltos",
                "0",
                loose.to_string(),
                Status::of(loose == 0),
            ));
            if let Some(o) = c.order {
                out.push(check(
                    file,
                    "orden de lectura",
                    format!("≥ {MIN_ORDER}"),
                    format!("{o:.3}"),
                    Status::of(o >= MIN_ORDER),
                ));
            }
            if let Some(n) = c.single_cells {
                out.push(check(
                    file,
                    "celdas de 1 carácter",
                    "0",
                    n.to_string(),
                    Status::of(n == 0),
                ));
            }
            if let Some((pdf, docx)) = c.images {
                out.push(check(
                    file,
                    "imágenes",
                    format!("= {pdf}"),
                    docx.to_string(),
                    Status::of(pdf == docx),
                ));
            }
            let pages = f.pages;
            out.push(roundtrip_check(
                file,
                "páginas tras docx → PDF",
                format!("{:.1}×–{:.1}× de {pages}", PAGE_RATIO.0, PAGE_RATIO.1),
                rt,
                rt_error,
                |r| {
                    let ratio = r.pages as f64 / pages.max(1) as f64;
                    Some((
                        format!("{} ({ratio:.2}×)", r.pages),
                        (PAGE_RATIO.0..=PAGE_RATIO.1).contains(&ratio),
                    ))
                },
            ));
        }
    }
    out
}

fn roundtrip_check(
    file: &str,
    what: &'static str,
    threshold: String,
    rt: Option<&Roundtrip>,
    error: Option<String>,
    eval: impl Fn(&Roundtrip) -> Option<(String, bool)>,
) -> Check {
    let Some(rt) = rt else {
        return check(file, what, threshold, "sin LibreOffice", Status::Skip);
    };
    if let Some(e) = error {
        return check(file, what, threshold, e, Status::Fail);
    }
    match eval(rt) {
        Some((value, ok)) => check(file, what, threshold, value, Status::of(ok)),
        None => check(file, what, threshold, "sin medida", Status::Fail),
    }
}

/// Informe en Markdown (solo nombres de archivo y métricas; nunca contenido de los documentos).
pub fn to_markdown(r: &Report) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Informe del corpus (spec §2.1)\n");
    match &r.libreoffice {
        Some(_) => {
            let _ = writeln!(s, "LibreOffice: encontrado (idas y vueltas evaluadas).\n");
        }
        None => {
            let _ = writeln!(
                s,
                "**LibreOffice: NO encontrado — {} umbrales de ida y vuelta saltados{}.**\n",
                r.skipped(),
                if r.require_libreoffice {
                    " (SP_REQUIRE_LIBREOFFICE=1: cuentan como fallidos)"
                } else {
                    " (no cuentan para el resultado)"
                }
            );
        }
    }
    let verdict = match (r.passed(), r.skipped()) {
        (false, _) => "NO PASA".to_owned(),
        (true, 0) => "PASA".to_owned(),
        (true, n) => format!("PASA (parcial: {n} saltados)"),
    };
    let _ = writeln!(s, "Resultado: **{verdict}**\n");
    let _ = writeln!(s, "## Conversiones\n");
    let _ = writeln!(
        s,
        "| Archivo | Págs. | Destino | Motor | s | Palabras | Palabras estrictas | Rescatadas (ident./tracking/letras/partidas) | Cifras numéricas | Hojas/diap. | Nº pág. sueltos | Ida y vuelta: págs. | Ida y vuelta: palabras | Dif. visual media / máx. | Peor tesela 30×30 (informativo) | Avisos |"
    );
    let _ = writeln!(
        s,
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for f in &r.files {
        for c in &f.conversions {
            let opt = |o: Option<String>| o.unwrap_or_else(|| "—".into());
            let (rt_pages, rt_words, visual, tiles) = match &c.roundtrip {
                None => (
                    "saltado".into(),
                    "saltado".into(),
                    "saltado".into(),
                    "saltado".into(),
                ),
                Some(rt) if rt.error.is_some() => (
                    format!("error: {}", rt.error.clone().unwrap_or_default()),
                    "—".into(),
                    "—".into(),
                    "—".into(),
                ),
                Some(rt) => (
                    format!(
                        "{} ({:.2}×)",
                        rt.pages,
                        rt.pages as f64 / f.pages.max(1) as f64
                    ),
                    opt(rt.words.as_ref().map(pct)),
                    opt(rt
                        .visual
                        .as_ref()
                        .map(|v| format!("{:.2} % / {:.2} %", v.mean() * 100.0, v.max() * 100.0))),
                    opt(rt.visual.as_ref().map(|v| {
                        let (page, worst) = v.worst_tile();
                        format!("{:.1} % (pág. {})", worst * 100.0, page + 1)
                    })),
                ),
            };
            let notices = if let Some(e) = &c.error {
                format!("ERROR: {e}")
            } else if c.notices.is_empty() {
                "—".into()
            } else {
                c.notices.join("; ")
            };
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {:.1} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                f.name,
                f.pages,
                c.to.extension(),
                opt(c.engine.clone()),
                c.seconds,
                opt(c.words.as_ref().map(pct)),
                opt(c.words.as_ref().map(|w| format!(
                    "{:.2} % ({}/{})",
                    w.strict_percent(),
                    w.strict,
                    w.expected
                ))),
                opt(c.words.as_ref().map(|w| {
                    let r = w.rescued;
                    format!("{}/{}/{}/{}", r.identifier, r.tracking, r.letters, r.split)
                })),
                opt(c
                    .numbers
                    .as_ref()
                    .map(|n| format!("{}/{} (+{} en frases)", n.found, n.expected, n.in_prose))),
                opt(c.slides.map(|n| n.to_string())),
                opt(c.loose_page_numbers.map(|n| n.to_string())),
                rt_pages,
                rt_words,
                visual,
                tiles,
                notices,
            );
        }
    }
    let _ = writeln!(s, "\n## Fidelidad (docx)\n");
    let _ = writeln!(
        s,
        "| Archivo | Orden de lectura | Celdas de 1 carácter | Imágenes PDF / docx | Ida y vuelta | Págs. | Posición media / máx. (pt) | Dif. visual media / máx. |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|");
    for f in &r.files {
        for c in f.conversions.iter().filter(|c| c.to == Format::Docx) {
            let base = format!(
                "| {} | {} | {} | {} ",
                f.name,
                c.order.map_or("—".into(), |o| format!("{:.3}", o)),
                c.single_cells.map_or("—".into(), |n| n.to_string()),
                c.images.map_or("—".into(), |(a, b)| format!("{a} / {b}")),
            );
            for (label, rt) in [("LibreOffice", &c.roundtrip), ("Word", &c.word_roundtrip)] {
                let Some(rt) = rt else { continue };
                let row = match &rt.error {
                    Some(e) => format!("| {label} | error: {e} | — | — |"),
                    None => format!(
                        "| {label} | {} | {} | {} |",
                        rt.pages,
                        rt.positions
                            .map_or("—".into(), |(m, x)| format!("{m:.1} / {x:.1}")),
                        rt.visual.as_ref().map_or("—".into(), |v| format!(
                            "{:.2} % / {:.2} %",
                            v.mean() * 100.0,
                            v.max() * 100.0
                        )),
                    ),
                };
                let _ = writeln!(s, "{base}{row}");
            }
        }
    }
    let _ = writeln!(s, "\n## Umbrales\n");
    let _ = writeln!(s, "| Archivo | Umbral | Criterio | Valor | Estado |");
    let _ = writeln!(s, "|---|---|---|---|---|");
    for c in &r.checks {
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} |",
            c.file,
            c.what,
            c.threshold,
            c.value,
            c.status.label()
        );
    }
    for f in &r.files {
        if let Some(c) = f.conversions.iter().find(|c| c.to == Format::Pptx)
            && let Some(v) = c.roundtrip.as_ref().and_then(|r| r.visual.as_ref())
        {
            let _ = writeln!(s, "\n## Diferencia visual por página — {}\n", f.name);
            let list: Vec<String> = v
                .pages
                .iter()
                .zip(&v.tiles)
                .enumerate()
                .map(|(i, (d, t))| {
                    format!("{}: {:.2} % (tesela {:.1} %)", i + 1, d * 100.0, t * 100.0)
                })
                .collect();
            let _ = writeln!(s, "{}", list.join(" · "));
        }
    }
    let _ = writeln!(
        s,
        "\n## Método\n\n\
         - Referencia de palabras: texto de página de PDFium partido por espacios (independiente \
         del tokenizador de sp-reflow); minúsculas, bordes sin puntuación, ligaduras expandidas, \
         números por su valor (`22.2%` = `22,2 %` = 0,222).\n\
         - «Palabras estrictas»: solo la forma literal, el guion U+2010 que PDFium omite y el \
         guion de corte a final de línea. «Palabras» suma además los rescates por defectos del \
         propio texto de PDFium, contados aparte por regla: trozos de identificador (rutas, \
         `CON_GUION_BAJO`, acabados en guion) unidos al siguiente de la misma fila, de la línea \
         siguiente o de una de las 3 siguientes; líneas con tracking repartidas en palabras de la \
         salida (ahí no se detecta una palabra pegada, p. ej. «NBAENSEMBLE»); rachas de letras \
         sueltas unidas; y tokens partidos en 2–3 palabras solo por una frontera visible \
         (puntuación, minúscula → mayúscula, fin de sigla, letra ↔ cifra; piezas de una letra \
         solo si son «a», «o», «y», «e», «u»). Dos palabras normales a ambos lados de un salto de \
         línea nunca se unen, y una palabra partida de más («contra señas») cuenta como perdida.\n\
         - Para docx se quitan de la referencia las líneas que se repiten (números aparte) en ≥ 50 % \
         de las páginas (cabeceras, pies y números de página) y las marcas de lista ordenada al \
         principio de línea.\n\
         - Cifras numéricas (xlsx): cada cifra de la página N debe ser una celda numérica de la \
         hoja N (multiconjunto). Solo queda exenta («en frases») la que va en una celda de texto \
         con ≥ {PROSE_MIN_WORDS} palabras con letras que contiene la cifra y su palabra vecina en \
         la referencia (cada aparición exime una vez). Falla si no hay ninguna cifra que comprobar \
         o si las exentas superan a las comprobadas.\n\
         - Diferencia visual: original y PDF de ida y vuelta renderizados a {VISUAL_WIDTH} px de \
         ancho; media de |Δ| por canal RGB / 255. La peor tesela de {TILE}×{TILE} px es \
         informativa (no es umbral).\n\
         - Ida y vuelta: Office → PDF con LibreOffice por el registro (`engine_mode = libre_office`)."
    );
    s
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn kind_follows_the_file_name() {
        assert_eq!(Kind::of(Path::new("a_xls.pdf")), Kind::Excel);
        assert_eq!(Kind::of(Path::new("b_ppt.pdf")), Kind::Slides);
        assert_eq!(Kind::of(Path::new("c.pdf")), Kind::Word);
        assert_eq!(Kind::of_role(Role::Spreadsheet), Kind::Excel);
        assert_eq!(Kind::of_role(Role::Presentation), Kind::Slides);
        assert_eq!(Kind::of_role(Role::Cv1), Kind::Word);
        assert_eq!(Kind::Excel.targets(), [Format::Xlsx, Format::Docx]);
    }

    #[test]
    fn visual_diff_is_a_fraction_of_full_scale() {
        let white = image::RgbaImage::from_pixel(4, 2, image::Rgba([255, 255, 255, 255]));
        let black = image::RgbaImage::from_pixel(4, 2, image::Rgba([0, 0, 0, 255]));
        let clear = image::RgbaImage::from_pixel(8, 4, image::Rgba([0, 0, 0, 0]));
        assert!((mean_abs_diff(&white, &black) - 1.0).abs() < 1e-9);
        assert!(mean_abs_diff(&white, &white).abs() < 1e-9);
        // Transparente = blanco; tamaños distintos se escalan.
        assert!(mean_abs_diff(&white, &clear).abs() < 1e-9);
    }

    #[test]
    fn worst_tile_finds_a_small_misplaced_detail_the_page_mean_dilutes() {
        let a = image::RgbaImage::from_pixel(90, 60, image::Rgba([255, 255, 255, 255]));
        let mut b = a.clone();
        for y in 0..30 {
            for x in 0..30 {
                b.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
        assert!((mean_abs_diff(&a, &b) - 1.0 / 6.0).abs() < 1e-9);
        assert!((worst_tile_diff(&a, &b, TILE) - 1.0).abs() < 1e-9);
    }

    fn page_ref(text: &str) -> Vec<RefTok> {
        reference(
            &[text.to_string()],
            RefOptions {
                drop_bands: false,
                drop_list_markers: false,
            },
        )
        .0
    }

    #[test]
    fn a_table_row_collapsed_into_one_text_cell_fails_the_numeric_gate() {
        let n = check_numbers(
            &page_ref("Crítica 4 22.2%"),
            &[0.222],
            &["Crítica 4".to_string()],
        );
        assert_eq!((n.found, n.expected, n.in_prose), (1, 2, 0));
        assert!(!n.passes());
    }

    #[test]
    fn a_figure_inside_real_prose_is_exempt_once() {
        let n = check_numbers(
            &page_ref("OWASP Top 10\r\nTotal 18"),
            &[18.0],
            &["OWASP Top 10".to_string(), "Total".to_string()],
        );
        assert_eq!((n.found, n.expected, n.in_prose), (1, 1, 1));
        assert!(n.passes());
        // Dos «10» en la página y uno solo en la frase: el segundo no queda exento.
        let n = check_numbers(
            &page_ref("OWASP Top 10\r\nTop 10\r\nTotal 18"),
            &[18.0],
            &["OWASP Top 10".to_string()],
        );
        assert_eq!((n.found, n.expected, n.in_prose), (1, 2, 1));
        // Frase partida en dos líneas de PDFium: la vecina es la última palabra de la anterior.
        let n = check_numbers(
            &page_ref("se devuelve en respuestas\r\n500.\r\nTotal 18"),
            &[18.0],
            &["se devuelve en respuestas 500.".to_string()],
        );
        assert_eq!((n.found, n.expected, n.in_prose), (1, 1, 1));
        // La palabra vecina tiene que estar en la celda.
        let n = check_numbers(&page_ref("Cuenta 10"), &[], &["OWASP Top 10".to_string()]);
        assert_eq!((n.expected, n.in_prose), (1, 0));
    }

    #[test]
    fn the_numeric_gate_never_passes_vacuously() {
        // Sin cifras que comprobar.
        let n = check_numbers(
            &page_ref("OWASP Top 10"),
            &[],
            &["OWASP Top 10".to_string()],
        );
        assert_eq!((n.expected, n.in_prose), (0, 1));
        assert!(!n.passes());
        // Más exentas que comprobadas.
        let n = Numbers {
            expected: 1,
            found: 1,
            in_prose: 2,
            missing: Vec::new(),
        };
        assert!(!n.passes());
    }

    fn word_file(conv: Conversion) -> FileReport {
        FileReport {
            name: "doc.pdf".into(),
            kind: Kind::Word,
            pages: 10,
            conversions: vec![conv],
        }
    }

    fn report(checks: Vec<Check>, require_libreoffice: bool) -> Report {
        Report {
            files: vec![word_file(Conversion::new(Format::Docx))],
            checks,
            libreoffice: None,
            require_libreoffice,
        }
    }

    #[test]
    fn skipped_checks_count_only_when_libreoffice_is_required() {
        let skip = check("doc.pdf", "x", "t", "v", Status::Skip);
        let pass = check("doc.pdf", "y", "t", "v", Status::Pass);
        assert!(report(vec![pass.clone(), skip.clone()], false).passed());
        assert!(!report(vec![pass.clone(), skip], true).passed());
        assert!(
            !report(
                vec![pass, check("doc.pdf", "z", "t", "v", Status::Fail)],
                false
            )
            .passed()
        );
        let md = to_markdown(&report(
            vec![check("doc.pdf", "x", "t", "v", Status::Skip)],
            false,
        ));
        assert!(md.contains("PASA (parcial: 1 saltados)"), "{md}");
    }

    #[test]
    fn an_empty_corpus_never_passes() {
        let r = Report {
            files: Vec::new(),
            checks: Vec::new(),
            libreoffice: None,
            require_libreoffice: false,
        };
        assert!(!r.passed());
    }

    #[test]
    fn a_conversion_error_is_a_failed_check() {
        let mut c = Conversion::new(Format::Docx);
        c.error = Some("EngineFailed".into());
        let checks = checks_for(&word_file(c));
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].status, Status::Fail);
        assert_eq!(checks[0].what, "conversión");
    }

    #[test]
    fn roundtrip_checks_skip_fail_on_error_and_fail_without_a_measure() {
        let measured = |_: &Roundtrip| None;
        let ok = |_: &Roundtrip| Some(("1".to_string(), true));
        assert_eq!(
            roundtrip_check("f", "w", "t".into(), None, None, ok).status,
            Status::Skip
        );
        let rt = Roundtrip::default();
        let e = roundtrip_check("f", "w", "t".into(), Some(&rt), Some("boom".into()), ok);
        assert_eq!((e.status, e.value.as_str()), (Status::Fail, "boom"));
        let none = roundtrip_check("f", "w", "t".into(), Some(&rt), None, measured);
        assert_eq!(
            (none.status, none.value.as_str()),
            (Status::Fail, "sin medida")
        );
        assert_eq!(
            roundtrip_check("f", "w", "t".into(), Some(&rt), None, ok).status,
            Status::Pass
        );
    }

    #[test]
    fn word_checks_cover_words_loose_page_numbers_and_page_ratio() {
        let mut c = Conversion::new(Format::Docx);
        c.words = Some(Coverage {
            expected: 100,
            found: 99,
            ..Coverage::default()
        });
        c.loose_page_numbers = Some(1);
        c.roundtrip = Some(Roundtrip {
            pages: 13,
            ..Roundtrip::default()
        });
        let checks = checks_for(&word_file(c));
        let status: Vec<(&str, Status)> = checks.iter().map(|c| (c.what, c.status)).collect();
        assert_eq!(
            status,
            [
                ("palabras", Status::Pass),
                ("números de página sueltos", Status::Fail),
                ("páginas tras docx → PDF", Status::Fail),
            ]
        );
    }

    #[test]
    fn the_output_folder_cannot_be_inside_the_examples() {
        let root = std::env::temp_dir().join(format!("sp-corpus-out-{}", std::process::id()));
        let examples = root.join("ejemplos");
        std::fs::create_dir_all(&examples).unwrap();
        assert!(check_out_dir(&examples, &examples).is_err());
        let inside = examples.join("no-existe/aun");
        assert!(check_out_dir(&examples, &inside).is_err());
        assert!(!examples.join("no-existe").exists(), "no crea nada");
        assert!(check_out_dir(&examples, &root.join("salida")).is_ok());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
