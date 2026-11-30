//! Memoria de Redactar con un escaneado largo con formulario. Es lenta y escribe más de 1 GB, así
//! que solo corre a mano y dentro de un Job Object con tope de memoria, que mide el pico de todo el
//! árbol (qpdf incluido): `scripts/measure-memory.ps1`.
//!
//! Variables: `SP_MEMORY_DIR` (carpeta del escaneado y de la salida; obligatoria),
//! `SP_MEMORY_PAGES` (100), `SP_MEMORY_FIELDS` (`primera` o `todas`: un campo de texto sin
//! apariencia en la primera página o en cada una) y `SP_MEMORY_KEEP_TEXT` (`1` = conservar el
//! texto). El escaneado se genera la primera vez y se reutiliza.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use sp_core::OutputTarget;
use sp_docops::{Box2, DocOp, RedactArea, Request, run};

/// A4 a 300 ppp.
const WIDTH: usize = 2480;
const HEIGHT: usize = 3508;

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Escribe el PDF objeto a objeto, sin tenerlo entero en memoria.
struct Writer {
    out: BufWriter<File>,
    at: u64,
    offsets: Vec<u64>,
}

impl Writer {
    fn raw(&mut self, bytes: &[u8]) {
        self.out.write_all(bytes).unwrap();
        self.at += bytes.len() as u64;
    }

    fn object(&mut self, number: usize, body: &str) {
        self.offsets[number] = self.at;
        self.raw(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
    }

    fn stream(&mut self, number: usize, dict: &str, data: &[u8]) {
        self.offsets[number] = self.at;
        let head = format!(
            "{number} 0 obj\n<< {dict} /Length {} >>\nstream\n",
            data.len()
        );
        self.raw(head.as_bytes());
        self.raw(data);
        self.raw(b"\nendstream\nendobj\n");
    }
}

/// Una página escaneada: blanco roto con grano, sin pérdida (Flate).
fn grain(seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut row = vec![0_u8; WIDTH * 3];
    let mut encoder = ZlibEncoder::new(Vec::with_capacity(16 << 20), Compression::fast());
    for _ in 0..HEIGHT {
        for byte in &mut row {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *byte = 232 + (state >> 60) as u8;
        }
        encoder.write_all(&row).unwrap();
    }
    encoder.finish().unwrap()
}

/// Escaneado de `pages` páginas con un campo de texto sin apariencia (y `/NeedAppearances`) en la
/// primera página o en todas.
fn scan(path: &Path, pages: usize, every_page: bool) {
    let with_field: Vec<usize> = if every_page {
        (0..pages).collect()
    } else {
        vec![0]
    };
    let total = 3 + 3 * pages + with_field.len();
    let mut w = Writer {
        out: BufWriter::new(File::create_new(path).unwrap()),
        at: 0,
        offsets: vec![0; total + 1],
    };
    w.raw(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");
    let widget = |k: usize| 4 + 3 * pages + k;
    for page in 0..pages {
        let (image, content, number) = (4 + 3 * page, 5 + 3 * page, 6 + 3 * page);
        w.stream(
            image,
            "/Type /XObject /Subtype /Image /Width 2480 /Height 3508 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8 /Filter /FlateDecode",
            &grain(page as u64 + 1),
        );
        w.stream(content, "", b"q 595.28 0 0 841.89 0 0 cm /Im0 Do Q");
        let annots = with_field
            .iter()
            .position(|&p| p == page)
            .map(|k| format!("/Annots [{} 0 R]", widget(k)))
            .unwrap_or_default();
        w.object(
            number,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595.28 841.89] /Resources << \
                 /XObject << /Im0 {image} 0 R >> /Font << /Helv 3 0 R >> >> /Contents {content} \
                 0 R {annots} >>"
            ),
        );
    }
    for (k, &page) in with_field.iter().enumerate() {
        w.object(
            widget(k),
            &format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (campo{k}) /V (Dato secreto {k}) \
                 /Rect [60 700 400 740] /P {} 0 R /F 4 /DA (/Helv 14 Tf 0 g) >>",
                6 + 3 * page
            ),
        );
    }
    w.object(
        3,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );
    let kids: Vec<String> = (0..pages).map(|p| format!("{} 0 R", 6 + 3 * p)).collect();
    w.object(
        2,
        &format!(
            "<< /Type /Pages /Kids [{}] /Count {pages} >>",
            kids.join(" ")
        ),
    );
    let fields: Vec<String> = (0..with_field.len())
        .map(|k| format!("{} 0 R", widget(k)))
        .collect();
    w.object(
        1,
        &format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{}] /NeedAppearances true \
             /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 3 0 R >> >> >> >>",
            fields.join(" ")
        ),
    );
    let xref = w.at;
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", total + 1);
    for offset in &w.offsets[1..] {
        table.push_str(&format!("{offset:010} 00000 n \n"));
    }
    table.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        total + 1
    ));
    w.raw(table.as_bytes());
    w.out.flush().unwrap();
}

fn megabytes(path: &Path) -> f64 {
    fs::metadata(path).unwrap().len() as f64 / 1_048_576.0
}

#[test]
#[ignore = "lenta y escribe más de 1 GB: se mide con scripts/measure-memory.ps1"]
fn redact_a_long_scanned_form() {
    let qpdf = qpdf_or_skip!();
    let dir = PathBuf::from(var("SP_MEMORY_DIR").expect("falta SP_MEMORY_DIR"));
    let pages: usize = var("SP_MEMORY_PAGES").map_or(100, |p| p.parse().unwrap());
    let every_page = var("SP_MEMORY_FIELDS").as_deref() == Some("todas");
    let keep_text = var("SP_MEMORY_KEEP_TEXT").as_deref() == Some("1");
    let fields = if every_page { "todas" } else { "primera" };
    fs::create_dir_all(&dir).unwrap();
    let input = dir.join(format!("escaneado-{pages}-{fields}.pdf"));
    if !input.is_file() {
        let partial = input.with_extension("parcial");
        let _ = fs::remove_file(&partial);
        scan(&partial, pages, every_page);
        fs::rename(&partial, &input).unwrap();
    }
    // Solo el redibujado de los campos (`redraw_form_fields`), para saber de dónde sale el pico.
    if var("SP_MEMORY_STEP").as_deref() == Some("redibujar") {
        let out = dir.join("redibujado.pdf");
        let _ = fs::remove_file(&out);
        let started = Instant::now();
        common::pdfium()
            .redraw_form_fields(&input, &out, &|| Ok(()))
            .unwrap();
        eprintln!(
            "MEDIDA redibujar paginas={pages} campos={fields} salida={:.1} MB tiempo={:.0} s",
            megabytes(&out),
            started.elapsed().as_secs_f64()
        );
        fs::remove_file(&out).unwrap();
        return;
    }
    // Sobre el campo de la primera página.
    let op = DocOp::Redact {
        areas: vec![RedactArea {
            page: 1,
            at: Box2 {
                x: 50.0,
                y: 95.0,
                w: 360.0,
                h: 55.0,
            },
        }],
        keep_text,
    };
    let request = Request {
        input: &input,
        password: None,
        images: &[],
        pdfium: common::pdfium(),
        certificate: None,
    };
    let started = Instant::now();
    let outcome = run(
        &qpdf,
        &op,
        &request,
        &OutputTarget::NextToInput,
        &common::ctx(),
    )
    .unwrap();
    let out = &outcome.outputs[0];
    eprintln!(
        "MEDIDA paginas={pages} campos={fields} conservar_texto={keep_text} entrada={:.1} MB \
         salida={:.1} MB tiempo={:.0} s",
        megabytes(&input),
        megabytes(out),
        started.elapsed().as_secs_f64()
    );
    fs::remove_file(out).unwrap();
}
