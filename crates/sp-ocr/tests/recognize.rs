#![allow(clippy::unwrap_used)]

mod common;

use sp_examples::Role;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::time::Duration;

use image::{GrayImage, Luma, imageops};
use sp_core::{CancelToken, ErrorCode, JobCtx};
use sp_ocr::{
    DEFAULT_LANGS, OCR_DPI, OCR_MAX_PIXELS, PageImage, PxRect, RecognizeOptions, Recognized,
    Recognizer, Tesseract, ocr_size, parse_hocr, render_for_ocr, synthetic_page,
};

const CV: Role = Role::Cv1;

/// Página `page` de un PDF de `docs/examples` (solo lectura) en grises a `dpi` ppp, en memoria.
fn rendered(name: Role, page: usize, dpi: u32) -> PageImage {
    let service = sp_pdf::test_service();
    let doc = service.open(&common::example(name), None).unwrap();
    let width = (doc.page_size_pt(page).0 * dpi as f32 / 72.0).round() as u32;
    let rgba = doc.render_page(page, width).unwrap();
    PageImage {
        gray: image::DynamicImage::ImageRgba8(rgba).into_luma8(),
        dpi,
    }
}

fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

fn options(text_pdf: bool) -> RecognizeOptions {
    RecognizeOptions {
        langs: DEFAULT_LANGS.to_vec(),
        text_pdf,
        timeout: Duration::from_secs(180),
    }
}

fn recognize(tess: &Tesseract, image: &PageImage) -> Recognized {
    tess.recognize(image, &options(false), &ctx()).unwrap()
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

fn read_text(r: &Recognized) -> String {
    let words: Vec<&str> = r.words().map(|w| w.text.as_str()).collect();
    words.join(" ")
}

/// Proporción de las palabras del texto digital de la página 0 del CV que aparecen en `r`.
fn cv_coverage(r: &Recognized) -> f64 {
    let service = sp_pdf::test_service();
    let doc = service.open(&common::example(CV), None).unwrap();
    let digital = long_words(&doc.page_text(0).unwrap());
    assert!(digital.len() > 50, "el CV debe tener texto digital");
    let read = long_words(&read_text(r));
    let found = digital.intersection(&read).count();
    let coverage = found as f64 / digital.len() as f64;
    eprintln!("cobertura {found}/{} = {coverage:.3}", digital.len());
    coverage
}

/// PDF de una página de `w`×`h` puntos con `text` en letra grande.
fn one_page_pdf(w: u32, h: u32, text: &str) -> Vec<u8> {
    let content = format!("BT /F1 96 Tf 150 {} Td ({text}) Tj ET", h - 300);
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>"
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        writeln!(pdf, "{} 0 obj\n{body}\nendobj", i + 1).unwrap();
    }
    let xref = pdf.len();
    writeln!(pdf, "xref\n0 {}\n0000000000 65535 f ", objects.len() + 1).unwrap();
    for offset in offsets {
        writeln!(pdf, "{offset:010} 00000 n ").unwrap();
    }
    writeln!(
        pdf,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
        objects.len() + 1
    )
    .unwrap();
    pdf.into_bytes()
}

#[test]
fn ocr_size_renders_at_300_dpi_with_a_pixel_cap() {
    assert_eq!(OCR_DPI, 300);
    assert_eq!(OCR_MAX_PIXELS, 25_000_000);
    assert_eq!(ocr_size(595.0, 842.0).unwrap(), (2479, 300));

    for (w, h) in [
        (2384.0_f32, 3370.0_f32),
        (3370.0, 2384.0),
        (14400.0, 14400.0),
        (10.0, 14400.0),
    ] {
        let (width, dpi) = ocr_size(w, h).unwrap();
        let height = (f64::from(width) * f64::from(h) / f64::from(w)).ceil() as u64;
        assert!(u64::from(width) * height <= OCR_MAX_PIXELS, "{w}x{h}");
        // Tesseract no admite lados mayores.
        assert!(height <= 32_767 && width <= 32_767, "{w}x{h}");
        assert!(dpi < OCR_DPI && dpi > 0, "{w}x{h}: {dpi}");
        // `dpi` y el ancho describen el mismo tamaño de página (la capa de texto lo usa).
        let width_pt = f64::from(width) * 72.0 / f64::from(dpi);
        assert!(
            (width_pt - f64::from(w)).abs() <= 72.0 / f64::from(dpi),
            "{w}x{h}: {width_pt}"
        );
    }
}

#[test]
fn ocr_size_rejects_impossible_pages() {
    for (w, h) in [
        (0.0, 842.0),
        (595.0, 0.0),
        (-595.0, 842.0),
        (595.0, -1.0),
        (f32::NAN, 842.0),
        (595.0, f32::INFINITY),
        (1.0e9, 1.0e9),
    ] {
        let err = ocr_size(w, h).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported, "{w}x{h}");
    }
}

const HOCR: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN"
    "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd">
<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="en" lang="en">
 <head><title></title></head>
 <body>
  <div class='ocr_page' id='page_1' title='image "page.png"; bbox 0 0 1000 1000; ppageno 0'>
   <div class='ocr_carea' id='block_1_1' title="bbox 100 200 900 260">
    <p class='ocr_par' id='par_1_1' lang='spa' title="bbox 100 200 900 260">
     <span class='ocr_line' id='line_1_1' title="bbox 100 200 900 260; baseline 0 -12; x_size 50; x_descenders 12; x_ascenders 12">
      <span class='ocrx_word' id='word_1_1' title='bbox 100 200 300 260; x_wconf 95'>&amp;</span>
      <span class='ocrx_word' id='word_1_2' title='bbox 320 200 500 260; x_wconf 85'><strong>Total</strong></span>
      <span class='ocrx_word' id='word_1_3' title='bbox 520 200 540 260; x_wconf 40'>   </span>
      <span class='ocrx_word' id='word_1_4' title='bbox 560 200 580 260; x_wconf 40'></span>
     </span>
     <span class='ocr_header' id='line_1_2' title="bbox 0 300 100 340; baseline 0.1 -10; x_size 30">
      <span class='ocrx_word' title='bbox 0 300 100 340; x_wconf 90'>Cabecera</span>
     </span>
     <span class='ocr_caption' id='line_1_3' title="bbox 0 400 100 440">
      <span class='ocrx_word' title='bbox 0 400 100 440; x_wconf 70'>Leyenda</span>
     </span>
     <span class='ocr_textfloat' id='line_1_4' title="bbox 0 500 100 540; baseline 0 0; x_size 40">
      <span class='ocrx_word' title='bbox 0 500 100 540; x_wconf 60'>Flotante</span>
     </span>
     <span class='ocr_line' id='line_1_5' title="bbox 0 600 100 640; baseline 0 0; x_size 40">
      <span class='ocrx_word' title='bbox 0 600 100 640; x_wconf 95'> </span>
     </span>
    </p>
   </div>
  </div>
 </body>
</html>
"#;

#[test]
fn parse_hocr_reads_lines_and_words() {
    let lines = parse_hocr(HOCR).unwrap();

    let texts: Vec<Vec<&str>> = lines
        .iter()
        .map(|l| l.words.iter().map(|w| w.text.as_str()).collect())
        .collect();
    // La línea sin ninguna palabra útil no aparece.
    assert_eq!(
        texts,
        [
            vec!["&", "Total"],
            vec!["Cabecera"],
            vec!["Leyenda"],
            vec!["Flotante"]
        ]
    );
    let first = &lines[0];
    assert_eq!(
        first.bbox,
        PxRect {
            x0: 100.0,
            y0: 200.0,
            x1: 900.0,
            y1: 260.0
        }
    );
    assert_eq!(first.baseline, 248.0);
    assert_eq!(first.x_size, 50.0);
    assert_eq!(first.words[0].conf, 95.0);
    assert_eq!(
        first.words[0].bbox,
        PxRect {
            x0: 100.0,
            y0: 200.0,
            x1: 300.0,
            y1: 260.0
        }
    );
    // Con pendiente, la línea base se toma en el centro: 340 - 10 + 0,1 · 50.
    assert!((lines[1].baseline - 335.0).abs() < 1e-3);
    // Sin `baseline` ni `x_size`: el borde inferior y la altura de la caja.
    assert_eq!(lines[2].baseline, 440.0);
    assert_eq!(lines[2].x_size, 40.0);
}

#[test]
fn parse_hocr_rejects_broken_xml() {
    for bad in ["<html><body><span class='ocr_line'>", "", "no es xml"] {
        let err = parse_hocr(bad).unwrap_err();
        assert_eq!(err.code, ErrorCode::EngineFailed, "{bad:?}");
    }
}

#[test]
fn recognized_lists_words_and_averages_confidence() {
    let mut r = Recognized {
        rotation: 0,
        width_px: 1000,
        height_px: 1000,
        dpi: 300,
        lines: parse_hocr(HOCR).unwrap(),
        text_pdf: None,
    };
    assert_eq!(r.words().count(), 5);
    assert_eq!(r.mean_confidence(), Some(80.0));
    r.lines.clear();
    assert_eq!(r.mean_confidence(), None);
}

#[test]
fn render_for_ocr_is_gray_at_300_dpi() {
    sp_examples::skip_unless!(Role::Cv1);
    let service = sp_pdf::test_service();
    let doc = service.open(&common::example(CV), None).unwrap();

    let image = render_for_ocr(&doc, 0).unwrap();

    let expected = rendered(CV, 0, 300);
    assert_eq!(image.dpi, 300);
    assert_eq!(image.gray.dimensions(), expected.gray.dimensions());
    assert!(image.gray.pixels().any(|p| p.0[0] < 100));
    assert_eq!(
        render_for_ocr(&doc, 999).unwrap_err().code,
        ErrorCode::Unsupported
    );
}

#[test]
fn reads_a_rendered_cv() {
    sp_examples::skip_unless!(Role::Cv1);
    let Some(tess) = common::tesseract() else {
        return;
    };
    let image = rendered(CV, 0, 300);

    let r = recognize(&tess, &image);

    assert_eq!(r.rotation, 0);
    assert_eq!((r.width_px, r.height_px), image.gray.dimensions());
    assert_eq!(r.dpi, 300);
    assert!(r.text_pdf.is_none());
    assert!(cv_coverage(&r) >= 0.9);
    assert!(r.mean_confidence().unwrap() > 60.0);
}

#[test]
fn rotated_scans_are_read_upright() {
    sp_examples::skip_unless!(Role::Cv1);
    let Some(tess) = common::tesseract() else {
        return;
    };
    let upright = rendered(CV, 0, 300);
    let (w, h) = upright.gray.dimensions();
    let cases: [(GrayImage, u16); 3] = [
        (imageops::rotate90(&upright.gray), 270),
        (imageops::rotate180(&upright.gray), 180),
        (imageops::rotate270(&upright.gray), 90),
    ];
    for (gray, expected) in cases {
        let r = recognize(&tess, &PageImage { gray, dpi: 300 });

        assert_eq!(r.rotation, expected);
        assert_eq!((r.width_px, r.height_px), (w, h), "derecha");
        assert!(cv_coverage(&r) >= 0.9, "giro {expected}");
    }
}

#[test]
fn blank_page_is_not_an_error() {
    let Some(tess) = common::tesseract() else {
        return;
    };
    let image = PageImage {
        gray: GrayImage::from_pixel(1240, 1754, Luma([255])),
        dpi: 150,
    };

    let r = tess.recognize(&image, &options(true), &ctx()).unwrap();

    assert!(r.lines.is_empty());
    assert_eq!(r.rotation, 0);
    // La capa mide lo que la imagen a sus ppp, aunque no sean 300.
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("capa.pdf");
    std::fs::write(&path, r.text_pdf.unwrap()).unwrap();
    let service = sp_pdf::test_service();
    let (width_pt, height_pt) = service.open(&path, None).unwrap().page_size_pt(0);
    assert!((width_pt - 1240.0 * 72.0 / 150.0).abs() < 1.0, "{width_pt}");
    assert!(
        (height_pt - 1754.0 * 72.0 / 150.0).abs() < 1.0,
        "{height_pt}"
    );
}

#[test]
fn huge_page_is_downscaled() {
    let Some(tess) = common::tesseract() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("plano.pdf");
    std::fs::write(
        &path,
        one_page_pdf(2384, 3370, "Plano general del edificio"),
    )
    .unwrap();
    let service = sp_pdf::test_service();
    let doc = service.open(&path, None).unwrap();

    let image = render_for_ocr(&doc, 0).unwrap();

    let (w, h) = image.gray.dimensions();
    assert!(u64::from(w) * u64::from(h) <= OCR_MAX_PIXELS, "{w}x{h}");
    assert!(image.dpi < 300);
    let r = recognize(&tess, &image);
    assert!(
        r.words().any(|word| word.text == "edificio"),
        "no se reconoció el texto de la página grande"
    );
}

#[test]
fn text_pdf_is_returned_when_asked() {
    sp_examples::skip_unless!(Role::Cv1);
    let Some(tess) = common::tesseract() else {
        return;
    };
    let image = rendered(CV, 0, 300);

    let r = tess.recognize(&image, &options(true), &ctx()).unwrap();

    let bytes = r.text_pdf.as_deref().unwrap();
    assert!(bytes.starts_with(b"%PDF"));
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("capa.pdf");
    std::fs::write(&path, bytes).unwrap();
    let service = sp_pdf::test_service();
    let doc = service.open(&path, None).unwrap();
    let extracted = long_words(&doc.page_text(0).unwrap());
    assert!(
        long_words(&read_text(&r))
            .iter()
            .any(|w| extracted.contains(w)),
        "PDFium no extrae ninguna palabra de la capa de texto"
    );
    // El tamaño de la capa es el de la imagen derecha a sus ppp.
    let (width_pt, height_pt) = doc.page_size_pt(0);
    assert!((width_pt - r.width_px as f32 * 72.0 / 300.0).abs() < 1.0);
    assert!((height_pt - r.height_px as f32 * 72.0 / 300.0).abs() < 1.0);
}

#[test]
fn recognize_honours_cancel_timeout_and_language_count() {
    sp_examples::skip_unless!(Role::Cv1);
    let Some(tess) = common::tesseract() else {
        return;
    };
    assert!(Recognizer::available(&tess));
    let image = rendered(CV, 0, 150);

    let token = CancelToken::new();
    token.cancel();
    let cancelled = tess.recognize(&image, &options(false), &JobCtx::for_test(token));
    // `map(drop)`: si fallara, no se volcaría el texto del CV.
    assert_eq!(cancelled.map(drop).unwrap_err().code, ErrorCode::Cancelled);

    let mut opts = options(false);
    opts.timeout = Duration::from_millis(1);
    let late = tess.recognize(&image, &opts, &ctx());
    assert_eq!(late.map(drop).unwrap_err().code, ErrorCode::Timeout);

    opts = options(false);
    opts.langs.clear();
    let none = tess.recognize(&image, &opts, &ctx()).map(drop).unwrap_err();
    assert_eq!(none.code, ErrorCode::Unsupported);
    assert!(none.user_detail);
}

#[test]
fn debug_output_never_shows_the_recognised_text() {
    let r = Recognized {
        rotation: 0,
        width_px: 1000,
        height_px: 1000,
        dpi: 300,
        lines: parse_hocr(HOCR).unwrap(),
        text_pdf: Some(b"Total secreto".to_vec()),
    };
    for shown in [
        format!("{r:?}"),
        format!("{:#?}", r.lines),
        format!("{:?}", r.words().next().unwrap()),
    ] {
        for secret in ["Total", "Cabecera", "Leyenda", "Flotante", "&", "84, 111"] {
            assert!(!shown.contains(secret), "{secret}: {shown}");
        }
    }
    // Lo demás sigue sirviendo para depurar.
    assert!(format!("{r:?}").contains("x_size"));
}

#[test]
fn parse_hocr_normalises_boxes_and_confidence() {
    let hocr = r#"<html><body>
      <span class='ocr_line' title="bbox 900 260 100 200">
        <span class='ocrx_word' title='bbox 300 260 100 200; x_wconf 250'>a</span>
        <span class='ocrx_word' title='bbox 320 200 500 260; x_wconf -4'>b</span>
      </span></body></html>"#;
    let lines = parse_hocr(hocr).unwrap();

    let upright = |x0, x1| PxRect {
        x0,
        y0: 200.0,
        x1,
        y1: 260.0,
    };
    assert_eq!(lines[0].bbox, upright(100.0, 900.0));
    assert_eq!(lines[0].words[0].bbox, upright(100.0, 300.0));
    assert_eq!(lines[0].words[0].conf, 100.0);
    assert_eq!(lines[0].words[1].conf, 0.0);
    assert_eq!(lines[0].x_size, 60.0);
}

/// Cajas de las palabras fiables de 4 letras o más que salen una sola vez.
fn unique_boxes(r: &Recognized) -> BTreeMap<String, PxRect> {
    let mut seen: BTreeMap<String, Vec<PxRect>> = BTreeMap::new();
    for w in r.words().filter(|w| w.conf >= 80.0 && w.text.len() >= 4) {
        seen.entry(w.text.clone()).or_default().push(w.bbox);
    }
    seen.into_iter()
        .filter_map(|(text, boxes)| match boxes[..] {
            [only] => Some((text, only)),
            _ => None,
        })
        .collect()
}

#[test]
fn rotated_word_boxes_match_the_upright_ones() {
    sp_examples::skip_unless!(Role::Cv1);
    let Some(tess) = common::tesseract() else {
        return;
    };
    let upright = rendered(CV, 0, 300);
    let expected = unique_boxes(&recognize(&tess, &upright));
    assert!(expected.len() > 30);
    let turned = PageImage {
        gray: imageops::rotate90(&upright.gray),
        dpi: 300,
    };

    let r = recognize(&tess, &turned);

    assert_eq!(r.rotation, 270);
    let got = unique_boxes(&r);
    let pairs: Vec<(PxRect, PxRect)> = expected
        .iter()
        .filter_map(|(text, a)| got.get(text).map(|b| (*a, *b)))
        .collect();
    assert!(pairs.len() > 30);
    for (a, b) in pairs {
        let off = [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1];
        assert!(off.iter().all(|d| d.abs() <= 3.0), "{a:?} != {b:?}");
    }
}

#[test]
fn text_layer_keeps_the_page_size_below_70_dpi() {
    let Some(tess) = common::tesseract() else {
        return;
    };
    // Una página enorme baja hasta 25 ppp; Tesseract no se fía de menos de 70.
    let image = PageImage {
        gray: GrayImage::from_pixel(1000, 1500, Luma([255])),
        dpi: 25,
    };

    let r = tess.recognize(&image, &options(true), &ctx()).unwrap();

    assert_eq!(r.dpi, 25);
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("capa.pdf");
    std::fs::write(&path, r.text_pdf.as_deref().unwrap()).unwrap();
    let service = sp_pdf::test_service();
    let (width_pt, height_pt) = service.open(&path, None).unwrap().page_size_pt(0);
    assert!((width_pt - 1000.0 * 72.0 / 25.0).abs() < 1.0, "{width_pt}");
    assert!(
        (height_pt - 1500.0 * 72.0 / 25.0).abs() < 1.0,
        "{height_pt}"
    );
}

/// Tamaño de letra más frecuente (por glifos), en puntos.
fn body_size(glyphs: &[sp_pdf::Glyph]) -> f32 {
    let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
    for g in glyphs.iter().filter(|g| !g.ch.is_whitespace()) {
        *counts.entry((g.size * 100.0).round() as u32).or_default() += 1;
    }
    let (size, _) = counts.into_iter().max_by_key(|(_, n)| *n).unwrap();
    size as f32 / 100.0
}

#[test]
fn synthetic_body_size_matches_the_digital_one() {
    sp_examples::skip_unless!(Role::Cv1, Role::Manual, Role::Thesis);
    let Some(tess) = common::tesseract() else {
        return;
    };
    // Calibri de 10 pt y Times de 11 y 12 pt.
    for (name, page, points) in [
        (CV, 0, 10.0),
        (Role::Manual, 2, 11.0),
        (Role::Thesis, 3, 12.0),
    ] {
        let service = sp_pdf::test_service();
        let doc = service.open(&common::example(name), None).unwrap();
        let digital = body_size(&doc.extract_page_without_images(page).unwrap().glyphs);
        assert!((digital - points).abs() < 0.1, "{name}: {digital}");
        let image = render_for_ocr(&doc, page).unwrap();

        let r = recognize(&tess, &image);

        let synthetic = body_size(&synthetic_page(&r, Vec::new()).glyphs);
        eprintln!("{name} p{page}: digital {digital} sintetico {synthetic}");
        assert!((synthetic - digital).abs() <= 0.5, "{name}: {synthetic}");
    }
}
