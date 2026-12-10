//! OCR como paso previo de PDF → Word, Excel y PowerPoint, con un reconocedor de mentira: no
//! necesita Tesseract.
#![allow(clippy::unwrap_used)]

use sp_convert::{ConversionEngine, ConvertRequest, Format, ReflowEngine};
use sp_core::{CancelToken, ErrorCode, JobCtx, OutputTarget, SpResult};
use sp_ocr::{
    DEFAULT_LANGS, Lang, OcrLine, OcrWord, PageImage, PxRect, RecognizeOptions, Recognized,
    Recognizer,
};
use sp_pdf::test_service;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const LOW: &str = "El OCR leyó con poca seguridad; revisa el resultado.";
const NOTHING_IN_ONE: &str = "En 1 página no se encontró texto legible.";
const SKIPPED: &str = "Se omitieron imágenes demasiado grandes.";

/// Devuelve la línea `Total   163` en cada página y apunta lo que le piden.
struct Fake {
    calls: AtomicUsize,
    asked: Mutex<Vec<RecognizeOptions>>,
    available: bool,
    /// Sin ninguna palabra.
    empty: bool,
    /// Sin ninguna palabra a partir de esta llamada (contando desde 0).
    empty_from: usize,
    conf: f32,
    rotation: u16,
    delay: Duration,
    /// Se cancela al reconocer la primera página.
    cancel: Option<CancelToken>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            asked: Mutex::new(Vec::new()),
            available: true,
            empty: false,
            empty_from: usize::MAX,
            conf: 95.0,
            rotation: 0,
            delay: Duration::ZERO,
            cancel: None,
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
        let word = |text: &str, x0: f32, x1: f32| OcrWord {
            text: text.to_owned(),
            bbox: PxRect {
                x0,
                y0: 400.0,
                x1,
                y1: 460.0,
            },
            conf: self.conf,
        };
        let line = OcrLine {
            bbox: PxRect {
                x0: 300.0,
                y0: 400.0,
                x1: 1100.0,
                y1: 460.0,
            },
            baseline: 450.0,
            x_size: 45.0,
            words: vec![word("Total", 300.0, 550.0), word("163", 950.0, 1100.0)],
        };
        let (w, h) = image.gray.dimensions();
        let (width_px, height_px) = match self.rotation {
            90 | 270 => (h, w),
            _ => (w, h),
        };
        Ok(Recognized {
            rotation: self.rotation,
            width_px,
            height_px,
            dpi: image.dpi,
            lines: if self.empty || call >= self.empty_from {
                Vec::new()
            } else {
                vec![line]
            },
            text_pdf: None,
        })
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// Página A4 del PDF de prueba.
enum Page {
    Digital,
    /// Una imagen gris a toda la página y un rectángulo negro donde el reconocedor de mentira
    /// dice que está «Total».
    Scanned,
    /// La imagen en cuatro tiras.
    Strips,
    /// Una imagen que declara 20 000 × 20 000 px con un byte de datos, a toda la página.
    Huge,
    /// La misma en media página: no es el escaneo.
    HugeHalf,
}

fn image_object(side: u32, data: &str) -> String {
    format!(
        "<< /Type /XObject /Subtype /Image /Width {side} /Height {side} /ColorSpace /DeviceGray \
         /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{data}\nendstream",
        data.len()
    )
}

/// PDF sin tabla xref (PDFium la reconstruye) con las páginas pedidas.
fn pdf(dir: &Path, pages: &[Page]) -> PathBuf {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        String::new(), // /Pages, al final
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        image_object(2, "C8C8C8C8>"),
        image_object(20000, "00>"),
    ];
    let mut kids = Vec::new();
    for page in pages {
        let content = match page {
            Page::Digital => {
                "BT /F1 12 Tf 72 700 Td (Un documento digital con texto de sobra) Tj ET".to_owned()
            }
            Page::Scanned => "q 595 0 0 842 0 0 cm /Im Do Q 0 g 76 734 50 10 re f".to_owned(),
            Page::Strips => (0..4)
                .map(|i| format!("q 595 0 0 210.5 0 {} cm /Im Do Q ", f64::from(i) * 210.5))
                .collect(),
            Page::Huge => "q 595 0 0 842 0 0 cm /Huge Do Q".to_owned(),
            Page::HugeHalf => "q 595 0 0 421 0 0 cm /Huge Do Q".to_owned(),
        };
        let number = objects.len() + 1;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R \
             /Resources << /Font << /F1 3 0 R >> /XObject << /Im 4 0 R /Huge 5 0 R >> >> >>",
            number + 1
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
        kids.push(format!("{number} 0 R"));
    }
    objects[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        kids.len()
    );
    let mut out = String::from("%PDF-1.5\n");
    for (i, body) in objects.iter().enumerate() {
        out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
    }
    out.push_str(&format!(
        "trailer\n<< /Root 1 0 R /Size {} >>\n%%EOF\n",
        objects.len() + 1
    ));
    let path = dir.join("prueba.pdf");
    std::fs::write(&path, out).unwrap();
    path
}

fn mixed(dir: &Path) -> PathBuf {
    pdf(dir, &[Page::Digital, Page::Scanned])
}

struct Run {
    result: SpResult<(Vec<PathBuf>, Vec<String>)>,
    out: tempfile::TempDir,
}

impl Run {
    fn ok(&self) -> (&Path, &[String]) {
        let (files, notices) = self.result.as_ref().unwrap();
        (&files[0], notices)
    }

    fn code(&self) -> ErrorCode {
        self.result.as_ref().unwrap_err().code
    }

    fn wrote_nothing(&self) -> bool {
        std::fs::read_dir(self.out.path()).unwrap().next().is_none()
    }
}

fn engine(fake: &Arc<Fake>) -> ReflowEngine {
    ReflowEngine::new(Arc::new(test_service())).with_ocr(Arc::clone(fake) as Arc<dyn Recognizer>)
}

fn convert_with(
    engine: &ReflowEngine,
    input: &Path,
    to: Format,
    options: serde_json::Value,
    ctx: &JobCtx,
) -> Run {
    let out = tempfile::tempdir().unwrap();
    let request = ConvertRequest {
        input: input.to_path_buf(),
        from: Format::Pdf,
        to,
        options,
        output: OutputTarget::Folder(out.path().to_path_buf()),
    };
    let result = engine.convert_with_notices(&request, ctx);
    Run { result, out }
}

fn convert(fake: &Arc<Fake>, input: &Path, to: Format, options: serde_json::Value) -> Run {
    let ctx = JobCtx::for_test(CancelToken::new());
    convert_with(&engine(fake), input, to, options, &ctx)
}

fn ocr() -> serde_json::Value {
    serde_json::json!({ "ocr": true })
}

fn calls(fake: &Fake) -> usize {
    fake.calls.load(Ordering::SeqCst)
}

fn entry_bytes(file: &Path, name: &str) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap();
    let mut bytes = Vec::new();
    zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
    bytes
}

fn entry(file: &Path, name: &str) -> String {
    String::from_utf8(entry_bytes(file, name)).unwrap()
}

fn slide_count(file: &Path) -> usize {
    zip::ZipArchive::new(std::fs::File::open(file).unwrap())
        .unwrap()
        .file_names()
        .filter_map(Result::ok)
        .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
        .count()
}

/// El PNG de la única imagen de la diapositiva `n`.
fn slide_picture(file: &Path, n: usize) -> image::RgbImage {
    let rels = entry(file, &format!("ppt/slides/_rels/slide{n}.xml.rels"));
    let target = rels
        .split("Target=\"../media/")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let png = entry_bytes(file, &format!("ppt/media/{target}"));
    image::load_from_memory(&png).unwrap().into_rgb8()
}

#[test]
fn without_the_option_nothing_changes_and_nothing_is_recognised() {
    let dir = tempfile::tempdir().unwrap();
    let input = mixed(dir.path());
    let fake = Arc::new(Fake::default());
    let ctx = JobCtx::for_test(CancelToken::new());
    let plain = ReflowEngine::new(Arc::new(test_service()));
    let today = convert_with(&plain, &input, Format::Xlsx, serde_json::Value::Null, &ctx);

    let run = convert(
        &fake,
        &input,
        Format::Xlsx,
        serde_json::json!({ "ocr": false }),
    );

    let (file, notices) = run.ok();
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(calls(&fake), 0);
    for sheet in ["xl/worksheets/sheet1.xml", "xl/worksheets/sheet2.xml"] {
        assert_eq!(entry(file, sheet), entry(today.ok().0, sheet), "{sheet}");
    }
    assert!(!entry(file, "xl/worksheets/sheet2.xml").contains("<v>"));
}

#[test]
fn only_the_scanned_page_is_recognised_into_the_workbook() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake::default());

    let run = convert(&fake, &mixed(dir.path()), Format::Xlsx, ocr());

    let (file, notices) = run.ok();
    assert_eq!(calls(&fake), 1);
    assert_eq!(notices, ["Se leyó con OCR 1 de 2 páginas."]);
    assert!(entry(file, "xl/workbook.xml").contains("name=\"Página 2\""));
    let sheet = entry(file, "xl/worksheets/sheet2.xml");
    assert!(sheet.contains("<v>163</v>"), "{sheet}");
    let asked = fake.asked.lock().unwrap();
    assert_eq!(asked[0].langs, DEFAULT_LANGS);
    assert!(!asked[0].text_pdf);
    // Sin tiempo límite en la tarea, el de cada página es de 180 s.
    assert_eq!(asked[0].timeout, Duration::from_secs(180));
}

#[test]
fn the_scanned_slide_has_the_erased_render_and_editable_text() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake::default());

    let run = convert(&fake, &mixed(dir.path()), Format::Pptx, ocr());

    let (file, _) = run.ok();
    assert_eq!(slide_count(file), 2);
    let slide = entry(file, "ppt/slides/slide2.xml");
    assert_eq!(slide.matches("<p:pic>").count(), 1, "{slide}");
    assert!(slide.contains("<a:t>Total"), "{slide}");
    assert!(slide.contains("163</a:t>"), "{slide}");
    let background = slide_picture(file, 2);
    // A4 a 300 ppp; donde estaba la tinta bajo «Total» queda el gris de alrededor.
    assert_eq!(background.width(), 2479);
    let pixel = background.get_pixel(425, 430).0;
    assert!(pixel.iter().all(|&c| c > 180), "{pixel:?}");
}

#[test]
fn a_sideways_scan_gets_an_upright_background() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake {
        rotation: 90,
        ..Fake::default()
    });

    let run = convert(&fake, &mixed(dir.path()), Format::Pptx, ocr());

    let background = slide_picture(run.ok().0, 2);
    assert!(background.width() > background.height());
    assert_eq!(background.height(), 2479);
    // Girada 90° en horario, la tinta de arriba a la izquierda (x 316..525, y 408..450) queda
    // arriba a la derecha.
    let pixel = background.get_pixel(background.width() - 430, 420).0;
    assert!(pixel.iter().all(|&c| c < 80), "{pixel:?}");
}

#[test]
fn word_gets_the_text_and_no_page_sized_picture() {
    let dir = tempfile::tempdir().unwrap();
    for input in [
        mixed(dir.path()),
        pdf(dir.path(), &[Page::Digital, Page::Strips]),
    ] {
        let fake = Arc::new(Fake::default());

        let run = convert(&fake, &input, Format::Docx, ocr());

        let document = entry(run.ok().0, "word/document.xml");
        assert!(document.contains("Total"), "{document}");
        assert!(document.contains("163"), "{document}");
        assert!(!document.contains("w:drawing"), "{document}");
        assert_eq!(calls(&fake), 1);
    }
}

#[test]
fn a_page_where_ocr_reads_nothing_keeps_its_content() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake {
        empty: true,
        ..Fake::default()
    });

    let run = convert(&fake, &mixed(dir.path()), Format::Docx, ocr());

    let (file, notices) = run.ok();
    assert_eq!(notices, [NOTHING_IN_ONE]);
    // La foto sigue en el documento.
    assert!(entry(file, "word/document.xml").contains("w:drawing"));
}

#[test]
fn low_confidence_is_announced() {
    let dir = tempfile::tempdir().unwrap();
    for (conf, expected) in [(45.0, true), (60.0, false), (95.0, false)] {
        let fake = Arc::new(Fake {
            conf,
            ..Fake::default()
        });

        let run = convert(&fake, &mixed(dir.path()), Format::Xlsx, ocr());

        let notices = run.ok().1;
        assert_eq!(
            notices.iter().any(|n| n == LOW),
            expected,
            "{conf}: {notices:?}"
        );
    }
}

#[test]
fn notices_count_only_the_pages_with_text() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Scanned, Page::Scanned, Page::Scanned]);
    let fake = Arc::new(Fake {
        empty_from: 1,
        ..Fake::default()
    });

    let run = convert(&fake, &input, Format::Xlsx, ocr());

    assert_eq!(
        run.ok().1,
        [
            "Se leyó con OCR 1 de 3 páginas.",
            "En 2 páginas no se encontró texto legible."
        ]
    );
}

#[test]
fn unused_words_do_not_count_as_low_confidence() {
    let dir = tempfile::tempdir().unwrap();
    // Ninguna llega a la confianza mínima: la página no usa su texto.
    let fake = Arc::new(Fake {
        conf: 10.0,
        ..Fake::default()
    });

    let run = convert(&fake, &mixed(dir.path()), Format::Docx, ocr());

    assert_eq!(run.ok().1, [NOTHING_IN_ONE]);
}

#[test]
fn only_images_that_are_not_the_scan_are_announced_as_omitted() {
    let dir = tempfile::tempdir().unwrap();
    for (page, expected) in [(Page::Huge, false), (Page::HugeHalf, true)] {
        let input = pdf(dir.path(), &[page]);
        let fake = Arc::new(Fake::default());

        let run = convert(&fake, &input, Format::Docx, ocr());

        let notices = run.ok().1;
        assert_eq!(
            notices.iter().any(|n| n == SKIPPED),
            expected,
            "{notices:?}"
        );
    }
}

#[test]
fn ocr_without_a_recogniser_is_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let input = mixed(dir.path());
    let ctx = JobCtx::for_test(CancelToken::new());
    let plain = ReflowEngine::new(Arc::new(test_service()));
    let run = convert_with(&plain, &input, Format::Xlsx, ocr(), &ctx);
    assert_eq!(run.code(), ErrorCode::EngineUnavailable);

    let fake = Arc::new(Fake {
        available: false,
        ..Fake::default()
    });
    let run = convert(&fake, &input, Format::Xlsx, ocr());
    assert_eq!(run.code(), ErrorCode::EngineUnavailable);
    assert!(run.wrote_nothing());
    assert_eq!(calls(&fake), 0);
}

#[test]
fn ocr_rejects_password_protected_pdfs() {
    let input = fixture("protegido-123.pdf");
    for options in [
        serde_json::json!({ "ocr": true }),
        serde_json::json!({ "ocr": true, "password": "123" }),
        serde_json::json!({ "ocr": true, "password": "mal" }),
    ] {
        let fake = Arc::new(Fake::default());

        let run = convert(&fake, &input, Format::Docx, options);

        // No es `Password`: pedirla no serviría de nada.
        let err = run.result.as_ref().unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported);
        assert!(err.user_detail);
        assert!(err.detail.as_deref().unwrap().contains("«Desbloquear»"));
        assert!(run.wrote_nothing());
        assert_eq!(calls(&fake), 0);
    }
}

#[test]
fn languages_come_from_the_options() {
    let dir = tempfile::tempdir().unwrap();
    let input = mixed(dir.path());
    let fake = Arc::new(Fake::default());
    let options = serde_json::json!({ "ocr": true, "ocr_langs": ["deu"] });
    convert(&fake, &input, Format::Xlsx, options).ok();
    assert_eq!(fake.asked.lock().unwrap()[0].langs, [Lang::Deu]);

    let options = serde_json::json!({ "ocr": true, "ocr_langs": ["klingon"] });
    let run = convert(&fake, &input, Format::Xlsx, options);
    assert_eq!(run.code(), ErrorCode::Unsupported);
    assert!(run.wrote_nothing());
}

#[test]
fn nothing_recognised_in_a_scan_is_no_text_found() {
    let input = fixture("escaneado.pdf");
    let fake = Arc::new(Fake {
        empty: true,
        ..Fake::default()
    });
    for to in [Format::Xlsx, Format::Pptx, Format::Docx] {
        let run = convert(&fake, &input, to, ocr());
        assert_eq!(run.code(), ErrorCode::NoTextFound, "{to:?}");
        assert!(run.wrote_nothing());

        let run = convert(&fake, &input, to, serde_json::json!({ "ocr": false }));
        assert_eq!(run.code(), ErrorCode::NoText, "{to:?}");
    }
    assert_eq!(calls(&fake), 3);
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

    let run = convert_with(&engine(&fake), &input, Format::Xlsx, ocr(), &ctx);

    assert_eq!(run.ok().1, ["Se leyó con OCR 3 de 3 páginas."]);
    let asked = fake.asked.lock().unwrap();
    assert_eq!(asked.len(), 3);
    assert!(asked.iter().all(|o| o.timeout == limit));
}

#[test]
fn cancelling_after_the_first_page_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let input = pdf(dir.path(), &[Page::Scanned, Page::Scanned, Page::Scanned]);
    for to in [Format::Xlsx, Format::Pptx, Format::Docx] {
        let cancel = CancelToken::new();
        let fake = Arc::new(Fake {
            cancel: Some(cancel.clone()),
            ..Fake::default()
        });
        let ctx = JobCtx::for_test(cancel);

        let run = convert_with(&engine(&fake), &input, to, ocr(), &ctx);

        assert_eq!(run.code(), ErrorCode::Cancelled, "{to:?}");
        assert!(run.wrote_nothing());
        assert_eq!(calls(&fake), 1);
    }
}

#[test]
fn ocr_rejects_pdfs_with_only_an_owner_password() {
    let input = fixture("solo-propietario.pdf");
    for options in [
        ocr(),
        serde_json::json!({ "ocr": true, "password": "dueno" }),
    ] {
        let fake = Arc::new(Fake::default());

        let run = convert(&fake, &input, Format::Docx, options);

        let err = run.result.as_ref().unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported);
        assert!(err.user_detail);
        assert!(err.detail.as_deref().unwrap().contains("«Desbloquear»"));
        assert!(run.wrote_nothing());
        assert_eq!(calls(&fake), 0);
    }
    // Sin OCR sigue funcionando.
    let fake = Arc::new(Fake::default());
    let run = convert(
        &fake,
        &input,
        Format::Docx,
        serde_json::json!({ "ocr": false }),
    );
    assert!(entry(run.ok().0, "word/document.xml").contains("restringidos"));
}
