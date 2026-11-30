//! PDF escaneado -> PDF buscable. La mayoría con un reconocedor de mentira; las dos últimas
//! pruebas usan el Tesseract de `vendor/` (`SKIP` si falta, salvo `SP_REQUIRE_TESSERACT`).
#![allow(clippy::unwrap_used)]

use image::{DynamicImage, GrayImage, RgbImage, imageops};
use sp_convert::{Availability, ConversionEngine, ConvertRequest, EngineId, Format, OcrEngine};
use sp_core::{CancelToken, ErrorCode, JobCtx, OutputTarget, SpResult};
use sp_examples::Role;
use sp_ocr::{
    DEFAULT_LANGS, Lang, OcrLine, OcrWord, PageImage, PxRect, RecognizeOptions, Recognized,
    Recognizer, Tesseract,
};
use sp_pdf::{ImageToPdfOptions, Margin, PageSize, PdfService, test_service};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const HAS_TEXT: &str = "Este PDF ya tiene texto: no necesita OCR.";
const LOW: &str = "El OCR leyó con poca seguridad; revisa el resultado.";
const NOTHING_IN_ONE: &str = "En 1 página no se encontró texto legible.";
const SIGNED: &str = "El PDF estaba firmado: la firma no es válida en la copia con OCR. \
                      Conserva el original.";

/// Página de solo texto como la de Tesseract, con `text` invisible.
fn text_pdf(width: f32, height: f32, text: &str, paint: &str) -> Vec<u8> {
    let content = format!(
        "BT 3 Tr /F1 12 Tf 100 {} Td ({text}) Tj ET{paint}",
        height - 100.0
    );
    pdf_bytes(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>"
        ),
        stream(&content),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ])
}

fn stream(content: &str) -> String {
    format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    )
}

fn pdf_bytes(objects: &[String]) -> Vec<u8> {
    let mut out = String::from("%PDF-1.5\n");
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Root 1 0 R /Size {} >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

struct Fake {
    calls: AtomicUsize,
    asked: Mutex<Vec<RecognizeOptions>>,
    available: bool,
    /// Sin ninguna palabra a partir de esta llamada (contando desde 0).
    empty_from: usize,
    conf: f32,
    delay: Duration,
    /// Se cancela al reconocer la primera página.
    cancel: Option<CancelToken>,
    /// Lo que dice la capa de texto (vacío: una capa sin texto).
    layer: &'static str,
    /// La «capa» además pinta: la copia ya no se ve como el original.
    paints: bool,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            asked: Mutex::new(Vec::new()),
            available: true,
            empty_from: usize::MAX,
            conf: 95.0,
            delay: Duration::ZERO,
            cancel: None,
            layer: "Total 163",
            paints: false,
        }
    }
}

impl Recognizer for Fake {
    fn available(&self) -> bool {
        self.available
    }

    fn recognize(
        &self,
        image: &PageImage,
        opts: &RecognizeOptions,
        ctx: &JobCtx,
    ) -> SpResult<Recognized> {
        ctx.check()?;
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        self.asked.lock().unwrap().push(opts.clone());
        std::thread::sleep(self.delay);
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        let (width_px, height_px) = image.gray.dimensions();
        let to_pt = |px: u32| px as f32 * 72.0 / image.dpi as f32;
        let bbox = PxRect {
            x0: 300.0,
            y0: 400.0,
            x1: 1100.0,
            y1: 460.0,
        };
        let empty = call >= self.empty_from;
        let line = OcrLine {
            bbox,
            baseline: 450.0,
            x_size: 45.0,
            words: vec![OcrWord {
                text: "Total".to_owned(),
                bbox,
                conf: self.conf,
            }],
        };
        let layer = if empty { "" } else { self.layer };
        let paint = if self.paints {
            " 0 g 0 0 200 200 re f"
        } else {
            ""
        };
        Ok(Recognized {
            rotation: 0,
            width_px,
            height_px,
            dpi: image.dpi,
            lines: if empty { Vec::new() } else { vec![line] },
            text_pdf: opts
                .text_pdf
                .then(|| text_pdf(to_pt(width_px), to_pt(height_px), layer, paint)),
        })
    }
}

#[derive(Clone, Copy)]
enum Page {
    Digital,
    /// Una imagen gris a toda la página.
    Scanned,
    /// La imagen en la mitad de arriba: abajo se ve lo que pinte la capa (que va debajo de todo).
    HalfScanned,
}

/// PDF A4 con las páginas pedidas.
fn pdf(dir: &Path, pages: &[Page]) -> PathBuf {
    pdf_with(dir, pages, "")
}

/// Como [`pdf`], con `catalog` dentro del catálogo.
fn pdf_with(dir: &Path, pages: &[Page], catalog: &str) -> PathBuf {
    let data = "C8C8C8C8>";
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"),
        String::new(), // /Pages, al final
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        format!(
            "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray \
             /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{data}\nendstream",
            data.len()
        ),
    ];
    let mut kids = Vec::new();
    for page in pages {
        let content = match page {
            Page::Digital => {
                "BT /F1 12 Tf 72 700 Td (Un documento digital con texto de sobra) Tj ET"
            }
            Page::Scanned => "q 595 0 0 842 0 0 cm /Im Do Q",
            Page::HalfScanned => "q 595 0 0 421 0 421 cm /Im Do Q",
        };
        let number = objects.len() + 1;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R \
             /Resources << /Font << /F1 3 0 R >> /XObject << /Im 4 0 R >> >> >>",
            number + 1
        ));
        objects.push(stream(content));
        kids.push(format!("{number} 0 R"));
    }
    objects[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        kids.len()
    );
    let path = dir.join("Escáner año (1).pdf");
    std::fs::write(&path, pdf_bytes(&objects)).unwrap();
    path
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

struct Run {
    result: SpResult<(Vec<PathBuf>, Vec<String>)>,
    out: tempfile::TempDir,
}

impl Run {
    fn ok(&self) -> (&Path, &[String]) {
        let (files, notices) = self.result.as_ref().unwrap();
        assert_eq!(files.len(), 1);
        (&files[0], notices)
    }

    fn code(&self) -> ErrorCode {
        self.result.as_ref().unwrap_err().code
    }

    fn wrote_nothing(&self) -> bool {
        std::fs::read_dir(self.out.path()).unwrap().next().is_none()
    }
}

fn run(engine: &OcrEngine, input: &Path, options: serde_json::Value, ctx: &JobCtx) -> Run {
    let out = tempfile::tempdir().unwrap();
    let request = ConvertRequest {
        input: input.to_path_buf(),
        from: Format::Pdf,
        to: Format::Pdf,
        options,
        output: OutputTarget::Folder(out.path().to_path_buf()),
    };
    let result = engine.convert_with_notices(&request, ctx);
    Run { result, out }
}

fn service() -> Arc<PdfService> {
    Arc::new(test_service())
}

fn engine(fake: &Arc<Fake>) -> OcrEngine {
    OcrEngine::new(service(), Arc::clone(fake) as Arc<dyn Recognizer>)
}

fn convert(fake: &Arc<Fake>, input: &Path, options: serde_json::Value) -> Run {
    let ctx = JobCtx::for_test(CancelToken::new());
    run(&engine(fake), input, options, &ctx)
}

fn calls(fake: &Fake) -> usize {
    fake.calls.load(Ordering::SeqCst)
}

/// Todos los caracteres de la página, glifo a glifo.
fn text_of(service: &PdfService, file: &Path, page: usize) -> String {
    let doc = service.open(file, None).unwrap();
    let content = doc.extract_page(page).unwrap();
    content.glyphs.iter().map(|g| g.ch).collect()
}

#[test]
fn it_only_turns_pdf_into_pdf() {
    let fake = Arc::new(Fake::default());
    let engine = engine(&fake);
    assert_eq!(engine.id(), EngineId::Tesseract);
    assert_eq!(engine.id().as_str(), "tesseract");
    assert_eq!(
        serde_json::to_value(EngineId::Tesseract).unwrap(),
        "tesseract"
    );
    assert!(engine.supports(Format::Pdf, Format::Pdf));
    assert!(!engine.supports(Format::Pdf, Format::Docx));
    assert!(!engine.supports(Format::Jpg, Format::Pdf));
    assert_eq!(engine.probe(), Availability::Ready);
}

#[test]
fn a_mixed_pdf_gets_a_layer_only_on_the_scanned_page() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Digital, Page::Scanned]);
    let original = std::fs::read(&input).unwrap();
    let fake = Arc::new(Fake::default());

    let run = convert(&fake, &input, serde_json::json!({ "to": "pdf" }));

    let (file, notices) = run.ok();
    assert_eq!(calls(&fake), 1);
    assert_eq!(notices, ["Se leyó con OCR 1 de 2 páginas."]);
    assert_eq!(file.file_name().unwrap(), "Escáner año (1)-ocr.pdf");
    assert_eq!(std::fs::read(&input).unwrap(), original);
    let service = service();
    assert!(text_of(&service, file, 1).contains("Total 163"));
    assert!(!text_of(&service, file, 0).contains("Total"));
    assert!(text_of(&service, file, 0).contains("documento digital"));
    let asked = fake.asked.lock().unwrap();
    assert!(asked[0].text_pdf);
    assert_eq!(asked[0].langs, DEFAULT_LANGS);
    assert_eq!(asked[0].timeout, Duration::from_secs(180));
}

#[test]
fn languages_come_from_the_options() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Scanned]);
    let fake = Arc::new(Fake::default());
    convert(&fake, &input, serde_json::json!({ "ocr_langs": ["deu"] })).ok();
    assert_eq!(fake.asked.lock().unwrap()[0].langs, [Lang::Deu]);

    let run = convert(
        &fake,
        &input,
        serde_json::json!({ "ocr_langs": ["klingon"] }),
    );
    assert_eq!(run.code(), ErrorCode::Unsupported);
    assert!(run.wrote_nothing());
}

#[test]
fn a_pdf_with_text_needs_no_ocr() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Digital, Page::Digital]);
    let fake = Arc::new(Fake::default());

    let run = convert(&fake, &input, serde_json::Value::Null);

    let err = run.result.as_ref().unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(err.user_detail);
    assert_eq!(err.detail.as_deref(), Some(HAS_TEXT));
    assert!(run.wrote_nothing());
    assert_eq!(calls(&fake), 0);
}

#[test]
fn nothing_recognised_is_no_text_found() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Digital, Page::Scanned]);
    let fake = Arc::new(Fake {
        empty_from: 0,
        ..Fake::default()
    });

    let run = convert(&fake, &input, serde_json::Value::Null);

    assert_eq!(run.code(), ErrorCode::NoTextFound);
    assert!(run.wrote_nothing());
    assert_eq!(calls(&fake), 1);
}

#[test]
fn notices_count_the_pages_and_the_confidence() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Scanned, Page::Scanned]);
    let fake = Arc::new(Fake {
        empty_from: 1,
        conf: 45.0,
        ..Fake::default()
    });

    let run = convert(&fake, &input, serde_json::Value::Null);

    assert_eq!(
        run.ok().1,
        [LOW, "Se leyó con OCR 1 de 2 páginas.", NOTHING_IN_ONE]
    );
}

#[test]
fn a_layer_that_adds_no_text_is_not_saved() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Scanned]);
    let fake = Arc::new(Fake {
        layer: "",
        ..Fake::default()
    });

    let run = convert(&fake, &input, serde_json::Value::Null);

    assert_eq!(run.code(), ErrorCode::InvalidOutput);
    assert!(run.wrote_nothing());
}

#[test]
fn a_copy_that_looks_different_is_not_saved() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Digital, Page::HalfScanned]);
    let fake = Arc::new(Fake {
        paints: true,
        ..Fake::default()
    });

    let run = convert(&fake, &input, serde_json::Value::Null);

    assert_eq!(run.code(), ErrorCode::InvalidOutput);
    assert!(run.wrote_nothing());
}

#[test]
fn a_pdf_that_cannot_be_rewritten_is_rejected_before_the_ocr() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Scanned]);
    // El contenido de la página pierde su /Length: PDFium lo abre igual.
    let mut bytes = std::fs::read(&input).unwrap();
    let at = bytes.windows(10).rposition(|w| w == b"<< /Length").unwrap();
    bytes[at + 3..at + 10].copy_from_slice(b"/Lengtx");
    std::fs::write(&input, bytes).unwrap();
    let fake = Arc::new(Fake::default());

    let run = convert(&fake, &input, serde_json::Value::Null);

    assert_eq!(run.code(), ErrorCode::CorruptPdf);
    assert!(run.wrote_nothing());
    assert_eq!(calls(&fake), 0);
}

#[test]
fn a_signed_pdf_is_converted_with_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf_with(
        dir.path(),
        &[Page::Scanned],
        "/AcroForm << /SigFlags 3 /Fields [] >>",
    );
    let fake = Arc::new(Fake::default());

    let run = convert(&fake, &input, serde_json::Value::Null);

    assert_eq!(run.ok().1, ["Se leyó con OCR 1 de 1 páginas.", SIGNED]);
}

#[test]
fn protected_pdfs_are_rejected_before_reading_any_page() {
    for name in ["protegido-123.pdf", "solo-propietario.pdf"] {
        for options in [
            serde_json::Value::Null,
            serde_json::json!({ "password": "123" }),
        ] {
            let fake = Arc::new(Fake::default());

            let run = convert(&fake, &fixture(name), options);

            // No es `Password`: pedirla no serviría de nada.
            let err = run.result.as_ref().unwrap_err();
            assert_eq!(err.code, ErrorCode::Unsupported, "{name}");
            assert!(err.user_detail);
            assert!(err.detail.as_deref().unwrap().contains("«Desbloquear»"));
            assert!(run.wrote_nothing());
            assert_eq!(calls(&fake), 0);
        }
    }
}

#[test]
fn without_tesseract_it_is_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Scanned]);
    let fake = Arc::new(Fake {
        available: false,
        ..Fake::default()
    });
    assert_eq!(
        engine(&fake).probe(),
        Availability::Missing("tesseract".to_owned())
    );

    let run = convert(&fake, &input, serde_json::Value::Null);

    assert_eq!(run.code(), ErrorCode::EngineUnavailable);
    assert!(run.wrote_nothing());
}

#[test]
fn the_time_limit_applies_to_each_page() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Scanned, Page::Scanned, Page::Scanned]);
    let fake = Arc::new(Fake {
        delay: Duration::from_millis(40),
        ..Fake::default()
    });
    let limit = Duration::from_millis(50);
    let ctx = JobCtx::for_test_with_timeout(CancelToken::new(), limit);

    let run = run(&engine(&fake), &input, serde_json::Value::Null, &ctx);

    assert_eq!(run.ok().1, ["Se leyó con OCR 3 de 3 páginas."]);
    assert!(
        fake.asked
            .lock()
            .unwrap()
            .iter()
            .all(|o| o.timeout == limit)
    );
}

#[test]
fn cancelling_halfway_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Scanned, Page::Scanned, Page::Scanned]);
    let cancel = CancelToken::new();
    let fake = Arc::new(Fake {
        cancel: Some(cancel.clone()),
        ..Fake::default()
    });
    let ctx = JobCtx::for_test(cancel);

    let run = run(&engine(&fake), &input, serde_json::Value::Null, &ctx);

    assert_eq!(run.code(), ErrorCode::Cancelled);
    assert!(run.wrote_nothing());
    assert_eq!(calls(&fake), 1);
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn tesseract() -> Option<Tesseract> {
    let dir = repo_root().join("vendor/tesseract");
    let tess = Tesseract::new(&dir, std::env::temp_dir().join("sp-ocr-sin-modelos"));
    match tess.probe() {
        Ok(()) => Some(tess),
        Err(why) => {
            assert!(
                std::env::var_os("SP_REQUIRE_TESSERACT").is_none(),
                "SP_REQUIRE_TESSERACT=1 pero Tesseract no está listo: {why}"
            );
            eprintln!("SKIP falta vendor/tesseract: {why}");
            None
        }
    }
}

const CV: Role = Role::Cv1;

/// La primera página del CV (solo lectura) como escaneo a 200 ppp, girada `turn` antes de
/// meterla en un PDF temporal.
fn scan(service: &PdfService, dir: &Path, turn: fn(&RgbImage) -> RgbImage) -> PathBuf {
    let cv = sp_examples::get(CV);
    let doc = service.open(&cv, None).unwrap();
    let width = (doc.page_size_pt(0).0 * 200.0 / 72.0).round() as u32;
    let page = DynamicImage::ImageRgba8(doc.render_page(0, width).unwrap()).into_rgb8();
    let jpg = dir.join("pagina.jpg");
    turn(&page).save(&jpg).unwrap();
    let out = dir.join("escaneo.pdf");
    let options = ImageToPdfOptions {
        page: PageSize::Auto,
        margin: Margin::None,
        ..ImageToPdfOptions::default()
    };
    service.images_to_pdf(&[jpg], &options, &out).unwrap();
    out
}

/// Palabras de 4 letras o más, sin mayúsculas ni tildes.
fn long_words(text: &str) -> BTreeSet<String> {
    let plain: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            'ñ' => 'n',
            other => other,
        })
        .collect();
    plain
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| w.chars().count() >= 4)
        .map(str::to_owned)
        .collect()
}

/// Proporción de las palabras del CV digital que se extraen de `file`.
fn coverage(service: &PdfService, file: &Path) -> f64 {
    let cv = sp_examples::get(CV);
    let digital = long_words(&service.open(&cv, None).unwrap().page_text(0).unwrap());
    assert!(digital.len() > 50);
    let read = long_words(&service.open(file, None).unwrap().page_text(0).unwrap());
    let coverage = digital.intersection(&read).count() as f64 / digital.len() as f64;
    eprintln!("cobertura {coverage:.3}");
    coverage
}

#[test]
fn a_real_scan_becomes_searchable_once() {
    sp_examples::skip_unless!(Role::Cv1);
    let Some(tess) = tesseract() else { return };
    let dir = tempfile::tempdir().unwrap();
    let service = service();
    let input = scan(&service, dir.path(), RgbImage::clone);
    let engine = OcrEngine::new(Arc::clone(&service), Arc::new(tess));
    let ctx = JobCtx::for_test(CancelToken::new());

    let first = run(&engine, &input, serde_json::Value::Null, &ctx);

    let (file, _) = first.ok();
    let pages = |p: &Path| service.open(p, None).unwrap().page_count();
    assert_eq!(pages(file), pages(&input));
    assert!(coverage(&service, file) >= 0.9);
    let size = |p: &Path| std::fs::metadata(p).unwrap().len();
    eprintln!("bytes {} -> {}", size(&input), size(file));
    assert!(size(file) as f64 <= size(&input) as f64 * 1.15 + 102_400.0);

    let again = run(&engine, file, serde_json::Value::Null, &ctx);
    let err = again.result.as_ref().unwrap_err();
    assert_eq!(err.detail.as_deref(), Some(HAS_TEXT));
    assert!(again.wrote_nothing());
}

/// Fracción de las cajas de palabra de la página que tienen píxeles oscuros debajo.
fn boxes_on_ink(service: &PdfService, file: &Path) -> f64 {
    let doc = service.open(file, None).unwrap();
    let content = doc.extract_page(0).unwrap();
    // Un píxel por punto y medio.
    let scale = 1.5_f32;
    let rgba = doc
        .render_page(0, (content.width * scale).round() as u32)
        .unwrap();
    let gray: GrayImage = DynamicImage::ImageRgba8(rgba).into_luma8();
    let words = content.glyphs.split(|g| g.ch.is_whitespace());
    let (mut on_ink, mut total) = (0_u32, 0_u32);
    for word in words.filter(|w| w.len() >= 4) {
        let Some(bbox) = word.iter().map(|g| g.bbox).reduce(|a, b| a.union(&b)) else {
            continue;
        };
        let px = |v: f32, max: u32| ((v * scale).max(0.0) as u32).min(max);
        let dark = (px(bbox.y0, gray.height())..px(bbox.y1, gray.height()))
            .flat_map(|y| {
                (px(bbox.x0, gray.width())..px(bbox.x1, gray.width())).map(move |x| (x, y))
            })
            .filter(|&(x, y)| gray.get_pixel(x, y).0[0] < 160)
            .count();
        total += 1;
        on_ink += u32::from(dark > 0);
    }
    assert!(total > 50, "{total}");
    f64::from(on_ink) / f64::from(total)
}

#[test]
fn a_sideways_scan_has_its_words_where_they_are_seen() {
    sp_examples::skip_unless!(Role::Cv1);
    let Some(tess) = tesseract() else { return };
    let dir = tempfile::tempdir().unwrap();
    let service = service();
    let input = scan(&service, dir.path(), imageops::rotate90);
    let engine = OcrEngine::new(Arc::clone(&service), Arc::new(tess));
    let ctx = JobCtx::for_test(CancelToken::new());

    let result = run(&engine, &input, serde_json::Value::Null, &ctx);

    let (file, _) = result.ok();
    assert!(coverage(&service, file) >= 0.9);
    let on_ink = boxes_on_ink(&service, file);
    eprintln!("cajas sobre tinta {on_ink:.3}");
    assert!(on_ink >= 0.95, "{on_ink}");
}
