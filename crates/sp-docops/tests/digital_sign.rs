//! Firma digital PAdES como actualización incremental, contra el `qpdf.exe` real y PDFium. Cada
//! salida se comprueba por fuera: empieza por el original byte a byte, `qpdf --check` limpio,
//! PDFium ve las firmas y cada CMS verifica (API de Windows; en macOS, RustCrypto) sobre su `/ByteRange`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[macro_use]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{ctx, encrypt, listing, name, pdfium, spec, validate_2b, verapdf, write};
use image::Rgb as Pixel;
use lopdf::{Document, Stream, dictionary};
use sp_core::{ErrorCode, JobOutcome, OutputTarget, SpResult};
use sp_docops::{Box2, Certificate, DocOp, Element, Placed, Request, run};
use sp_organize::Qpdf;
use sp_sign::Password;

const PW: &str = "Seraphin-prueba-1";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/sign")
        .join(name)
}

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn invisible() -> DocOp {
    DocOp::DigitalSign {
        field: None,
        reason: Some("Conforme".to_owned()),
        location: Some("Málaga".to_owned()),
    }
}

fn visible(page: u32, at: Box2, image: bool) -> DocOp {
    let element = if image {
        Element::Image { at, source: 0 }
    } else {
        Element::Rect {
            at,
            stroke: Some(sp_docops::Rgb(0x72, 0x2f, 0x38)),
            fill: None,
            width: 1.0,
        }
    };
    DocOp::DigitalSign {
        field: Some(Placed { page, element }),
        reason: None,
        location: None,
    }
}

/// Firma `input` junto a él con el `.pfx` `pfx` y comprueba que la entrada no cambia y que con
/// error no aparece nada.
fn sign_with(
    q: &Qpdf,
    op: &DocOp,
    input: &Path,
    images: &[&Path],
    pfx: &str,
    password: &str,
) -> SpResult<JobOutcome> {
    let dir = input.parent().unwrap();
    let (before, files) = (fs::read(input).unwrap(), listing(dir));
    let certificate = Certificate::new(fixture(pfx), Password::from(password.to_owned()));
    let request = Request {
        input,
        password: None,
        images,
        pdfium: pdfium(),
        certificate: Some(&certificate),
    };
    let result = run(q, op, &request, &OutputTarget::NextToInput, &ctx());
    assert!(fs::read(input).unwrap() == before, "la entrada cambió");
    if result.is_err() {
        assert_eq!(listing(dir), files, "quedó un archivo tras un error");
    }
    result
}

fn sign(q: &Qpdf, op: &DocOp, input: &Path) -> SpResult<JobOutcome> {
    sign_with(q, op, input, &[], "rsa2048.pfx", PW)
}

fn single(outcome: &JobOutcome) -> PathBuf {
    assert_eq!(outcome.outputs.len(), 1);
    outcome.outputs[0].clone()
}

fn refused(result: SpResult<JobOutcome>, code: ErrorCode) -> String {
    let e = result.expect_err("tenía que fallar");
    assert_eq!(e.code, code, "{e:?}");
    e.detail.unwrap_or_default()
}

// --- Comprobaciones por fuera ------------------------------------------------------------------

/// Todas las `/ByteRange` del archivo, en orden.
fn byte_ranges(bytes: &[u8]) -> Vec<[usize; 4]> {
    let key = b"/ByteRange";
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(pos) = bytes[at..].windows(key.len()).position(|w| w == key) {
        let start = at + pos + key.len();
        let open = start + bytes[start..].iter().position(|&b| b == b'[').unwrap();
        let close = open + bytes[open..].iter().position(|&b| b == b']').unwrap();
        let numbers: Vec<usize> = std::str::from_utf8(&bytes[open + 1..close])
            .unwrap()
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect();
        found.push(numbers.try_into().unwrap());
        at = close;
    }
    found
}

/// El CMS del hueco de `range` (sin el relleno de ceros: se corta por la longitud DER).
fn cms_in(bytes: &[u8], range: [usize; 4]) -> Vec<u8> {
    let hole = &bytes[range[1]..range[2]];
    assert_eq!(hole[0], b'<');
    assert_eq!(*hole.last().unwrap(), b'>');
    let hex = std::str::from_utf8(&hole[1..hole.len() - 1]).unwrap();
    let raw: Vec<u8> = (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    assert_eq!(raw[0], 0x30);
    let (len, header) = match raw[1] {
        n if n < 0x80 => (usize::from(n), 2),
        n => {
            let count = usize::from(n & 0x7f);
            let len = raw[2..2 + count]
                .iter()
                .fold(0, |acc, &b| (acc << 8) | usize::from(b));
            (len, 2 + count)
        }
    };
    assert!(
        raw[header + len..].iter().all(|&b| b == 0),
        "basura tras el CMS"
    );
    raw[..header + len].to_vec()
}

fn qpdf_check(q: &Qpdf, path: &Path) {
    assert_eq!(
        warnings(q, path),
        Vec::<String>::new(),
        "qpdf --check con avisos"
    );
}

/// Los avisos de `qpdf --check`, sin la ruta del archivo.
fn warnings(q: &Qpdf, path: &Path) -> Vec<String> {
    let text = path.to_str().unwrap();
    let run = q
        .run(&["--check".to_owned(), text.to_owned()], &ctx())
        .expect("qpdf --check falló");
    let mut found: Vec<String> = run
        .stderr
        .lines()
        .filter(|l| l.starts_with("WARNING"))
        .map(|l| l.replace(text, "").trim().to_owned())
        .collect();
    found.sort();
    found
}

/// Lo que se comprueba de toda salida firmada: `signatures` firmas en total, la última de
/// `certificate`.
fn assert_signed(q: &Qpdf, original: &Path, signed: &Path, signatures: usize, certificate: &str) {
    assert_signed_with(q, original, signed, signatures, certificate, true);
}

/// Como [`assert_signed`]; sin `structure` no se mira la estructura con lopdf (que, con una entrada
/// de referencia en la posición 0, reconstruye el archivo y lee la revisión equivocada).
fn assert_signed_with(
    q: &Qpdf,
    original: &Path,
    signed: &Path,
    signatures: usize,
    certificate: &str,
    structure: bool,
) {
    // Para comprobarlas con otras herramientas (pyHanko, Acrobat): `SP_SIGN_DUMP=<carpeta>`.
    if let Some(dump) = std::env::var_os("SP_SIGN_DUMP") {
        let dump = PathBuf::from(dump);
        fs::create_dir_all(&dump).unwrap();
        let mut target = dump.join(name(signed));
        for n in 2.. {
            if !target.exists() {
                break;
            }
            target = dump.join(format!("{n}-{}", name(signed)));
        }
        fs::copy(signed, target).unwrap();
    }
    let (before, after) = (fs::read(original).unwrap(), fs::read(signed).unwrap());
    assert!(after.len() > before.len());
    assert!(after.starts_with(&before), "no empieza por el original");
    assert!(after.ends_with(b"%%EOF\n"));
    // Ningún aviso de qpdf que el original no tuviera ya.
    let (had, has) = (warnings(q, original), warnings(q, signed));
    let new: Vec<&String> = has.iter().filter(|w| !had.contains(w)).collect();
    assert!(new.is_empty(), "avisos nuevos: {new:?}");

    let ranges = byte_ranges(&after);
    assert_eq!(ranges.len(), signatures, "firmas en el archivo");
    let seen = pdfium().signature_contents(signed).unwrap();
    assert_eq!(seen.len(), signatures, "firmas que ve PDFium");
    for (i, range) in ranges.iter().enumerate() {
        assert_eq!(range[0], 0);
        let end = range[2] + range[3];
        if i + 1 == ranges.len() {
            assert_eq!(end, after.len(), "la última no cubre todo el archivo");
            assert!(
                range[1] > before.len(),
                "la firma nueva cae dentro del original"
            );
        } else {
            assert!(end <= before.len());
            assert!(
                after[end..].starts_with(b"\n") || after[end - 1] == b'\n' || end == before.len()
            );
        }
        let cms = cms_in(&after, *range);
        let parts: [&[u8]; 2] = [&after[..range[1]], &after[range[2]..end]];
        let signer = sp_sign::verify_detached(&cms, &parts).expect("la firma no verifica");
        if i + 1 == ranges.len() {
            let expected =
                sp_sign::Signer::open(&fixture(certificate), Password::from(PW.to_owned()))
                    .unwrap();
            assert_eq!(signer, expected.certificate_der());
            // Un byte cambiado dentro de lo firmado: deja de verificar.
            let mut tampered = after[..range[1]].to_vec();
            let last = tampered.len() - 10;
            tampered[last] ^= 1;
            assert!(sp_sign::verify_detached(&cms, &[&tampered, &after[range[2]..end]]).is_err());
        }
        assert!(
            seen.iter().any(|s| s.starts_with(&cms)),
            "PDFium no ve ese CMS"
        );
    }

    if !structure {
        return;
    }
    // Estructura: campo /Sig en el formulario, widget en la página, SigFlags 3, /M.
    let doc = Document::load(signed).unwrap();
    let catalog = doc.catalog().unwrap();
    let form = doc
        .dereference(catalog.get(b"AcroForm").unwrap())
        .unwrap()
        .1
        .as_dict()
        .unwrap();
    assert_eq!(form.get(b"SigFlags").unwrap().as_i64().unwrap() & 3, 3);
    let fields = doc
        .dereference(form.get(b"Fields").unwrap())
        .unwrap()
        .1
        .as_array()
        .unwrap();
    let sig_fields: Vec<&lopdf::Dictionary> = fields
        .iter()
        .map(|f| doc.dereference(f).unwrap().1.as_dict().unwrap())
        .filter(|f| f.get(b"FT").ok().and_then(|t| t.as_name().ok()) == Some(b"Sig"))
        .collect();
    assert!(sig_fields.len() >= signatures.min(1));
    let newest = sig_fields.last().unwrap();
    let value = doc
        .dereference(newest.get(b"V").unwrap())
        .unwrap()
        .1
        .as_dict()
        .unwrap();
    assert_eq!(value.get(b"Type").unwrap().as_name().unwrap(), b"Sig");
    assert_eq!(
        value.get(b"SubFilter").unwrap().as_name().unwrap(),
        b"ETSI.CAdES.detached"
    );
    let m = value.get(b"M").unwrap().as_str().unwrap();
    assert!(m.starts_with(b"D:20"), "{m:?}");
    assert_eq!(newest.get(b"F").unwrap().as_i64().unwrap() & 4, 4);
    let page = newest.get(b"P").unwrap().as_reference().unwrap();
    let annots = doc
        .dereference(doc.get_dictionary(page).unwrap().get(b"Annots").unwrap())
        .unwrap()
        .1
        .as_array()
        .unwrap();
    assert!(annots.iter().any(|a| {
        doc.dereference(a)
            .ok()
            .and_then(|(_, a)| a.as_dict().ok())
            .is_some_and(|a| std::ptr::eq(a, *newest))
    }));
    assert!(newest.get(b"AP").is_ok(), "sin apariencia");
}

/// Lo que se añadió tras el original.
fn appended<'a>(original: &Path, signed: &'a [u8]) -> &'a [u8] {
    &signed[fs::metadata(original).unwrap().len() as usize..]
}

// --- Documentos --------------------------------------------------------------------------------

/// Con xref en flujo (y flujos de objetos) hecho por qpdf.
fn with_xref_stream(q: &Qpdf, plain: &Path) -> PathBuf {
    rewritten(q, plain, "flujo.pdf", "--object-streams=generate")
}

/// Con tabla clásica (sin flujos de objetos) hecho por qpdf.
fn with_table(q: &Qpdf, plain: &Path) -> PathBuf {
    rewritten(q, plain, "tabla.pdf", "--object-streams=disable")
}

fn rewritten(q: &Qpdf, plain: &Path, name: &str, option: &str) -> PathBuf {
    let out = plain.with_file_name(name);
    q.run(
        &[
            option.to_owned(),
            plain.to_str().unwrap().to_owned(),
            out.to_str().unwrap().to_owned(),
        ],
        &ctx(),
    )
    .unwrap();
    out
}

fn obj(out: &mut Vec<u8>, offsets: &mut Vec<(u32, usize)>, number: u32, body: &[u8]) {
    offsets.push((number, out.len()));
    out.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(b"\nendobj\n");
}

/// Un PDF híbrido: tabla clásica con `/XRefStm`; la página está en un flujo de objetos que solo
/// lista el flujo de referencias.
fn hybrid(dir: &Path) -> PathBuf {
    let mut out = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    obj(
        &mut out,
        &mut offsets,
        1,
        b"<< /Type /Catalog /Pages 2 0 R >>",
    );
    obj(
        &mut out,
        &mut offsets,
        2,
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    );
    let content = b"BT /F1 14 Tf 20 250 Td (pagina1) Tj ET";
    let mut body = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    body.extend_from_slice(content);
    body.extend_from_slice(b"\nendstream");
    obj(&mut out, &mut offsets, 4, &body);
    let page = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>";
    let head = b"3 0 ";
    let mut data = head.to_vec();
    data.extend_from_slice(page);
    let mut body = format!(
        "<< /Type /ObjStm /N 1 /First {} /Length {} >>\nstream\n",
        head.len(),
        data.len()
    )
    .into_bytes();
    body.extend_from_slice(&data);
    body.extend_from_slice(b"\nendstream");
    obj(&mut out, &mut offsets, 5, &body);
    // Flujo de referencias con solo la entrada del objeto 3 (tipo 2, en el 5, índice 0).
    let entries = [2u8, 0, 0, 0, 5, 0, 0];
    let mut body = format!(
        "<< /Type /XRef /Size 7 /W [1 4 2] /Index [3 1] /Length {} >>\nstream\n",
        entries.len()
    )
    .into_bytes();
    body.extend_from_slice(&entries);
    body.extend_from_slice(b"\nendstream");
    obj(&mut out, &mut offsets, 6, &body);
    let xrefstm = offsets.last().unwrap().1;
    let table = out.len();
    // El objeto 3 no está en la tabla: solo en el flujo.
    out.extend_from_slice(b"xref\n0 3\n0000000000 65535 f \n");
    for (number, at) in &offsets {
        if *number == 4 {
            out.extend_from_slice(b"4 3\n");
        }
        out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size 7 /Root 1 0 R /XRefStm {xrefstm} >>\nstartxref\n{table}\n%%EOF\n"
        )
        .as_bytes(),
    );
    let path = dir.join("hibrido.pdf");
    fs::write(&path, out).unwrap();
    path
}

/// `plain` con una actualización incremental previa (cambia el Info) sin salto de línea final.
fn updated_before(plain: &Path) -> PathBuf {
    let mut bytes = fs::read(plain).unwrap();
    let doc = Document::load(plain).unwrap();
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let size = doc.max_id + 1;
    let tail = String::from_utf8_lossy(&bytes[bytes.len() - 40..]).into_owned();
    let prev: usize = tail
        .split("startxref")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    if !bytes.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    let at = bytes.len();
    bytes.extend_from_slice(format!("{size} 0 obj\n<< /Title (Revisado) >>\nendobj\n").as_bytes());
    let table = bytes.len();
    bytes.extend_from_slice(
        format!(
            "xref\n{size} 1\n{at:010} 00000 n \ntrailer\n<< /Size {} /Root {} {} R /Info {size} 0 R /Prev {prev} >>\nstartxref\n{table}\n%%EOF",
            size + 1,
            root.0,
            root.1
        )
        .as_bytes(),
    );
    let path = plain.with_file_name("revisado.pdf");
    fs::write(&path, bytes).unwrap();
    path
}

/// Página de 400 × 300 con `CropBox` desplazado y `/Rotate 90`.
fn rotated(dir: &Path) -> PathBuf {
    let mut d = Document::with_version("1.7");
    let tree = d.new_object_id();
    let content = d.add_object(Stream::new(
        lopdf::Dictionary::new(),
        b"0.9 g 0 0 400 300 re f".to_vec(),
    ));
    let page = d.add_object(dictionary! {
        "Type" => "Page", "Parent" => tree,
        "MediaBox" => vec![0.into(), 0.into(), 400.into(), 300.into()],
        "CropBox" => vec![50.into(), 20.into(), 350.into(), 280.into()],
        "Rotate" => 90,
        "Resources" => lopdf::Dictionary::new(),
        "Contents" => content,
    });
    d.objects.insert(
        tree,
        dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] }.into(),
    );
    let catalog = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    d.trailer.set("Root", catalog);
    let path = dir.join("girada.pdf");
    d.save(&path).unwrap();
    path
}

/// Cuatro cuadrantes: rojo y verde arriba, azul y negro abajo.
fn quadrants(path: &Path) -> PathBuf {
    image::RgbImage::from_fn(40, 20, |x, y| {
        Pixel(match (x < 20, y < 10) {
            (true, true) => [255, 0, 0],
            (false, true) => [0, 255, 0],
            (true, false) => [0, 0, 255],
            (false, false) => [0, 0, 0],
        })
    })
    .save(path)
    .unwrap();
    path.to_path_buf()
}

// --- Pruebas -----------------------------------------------------------------------------------

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn invisible_signature_is_an_incremental_update_over_a_classic_xref() {
    let q = qpdf_or_skip!();
    let d = dir();
    let plain = write(&d.path().join("doc.pdf"), &spec(2));
    let input = with_table(&q, &plain);

    let outcome = sign(&q, &invisible(), &input).unwrap();

    let signed = single(&outcome);
    assert_eq!(name(&signed), "tabla-firmado-digital.pdf");
    assert_signed(&q, &input, &signed, 1, "rsa2048.pfx");
    let bytes = fs::read(&signed).unwrap();
    let tail = appended(&input, &bytes);
    let text = String::from_utf8_lossy(tail);
    assert!(text.contains("\nxref\n"), "tabla clásica");
    assert!(
        text.contains("\nxref\n0 1\n0000000000 65535 f \n"),
        "falta la entrada libre del objeto 0"
    );
    assert!(!text.contains("/XRef"), "no tocaba flujo de referencias");
    assert!(text.contains("/Reason"), "motivo");
    // Quién firma se dice al terminar (el nombre del certificado).
    assert!(
        outcome
            .notices
            .iter()
            .any(|n| n.contains("«Prueba Seraphin RSA 2048»")),
        "{:?}",
        outcome.notices
    );
    // Ni contraseña ni ruta del certificado en los avisos.
    for notice in &outcome.notices {
        assert!(!notice.contains(PW) && !notice.contains(".pfx"));
    }
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn xref_stream_input_gets_an_xref_stream_update() {
    let q = qpdf_or_skip!();
    let d = dir();
    let plain = write(&d.path().join("doc.pdf"), &spec(2));
    let input = with_xref_stream(&q, &plain);

    let signed = single(&sign(&q, &invisible(), &input).unwrap());

    assert_signed(&q, &input, &signed, 1, "rsa2048.pfx");
    let bytes = fs::read(&signed).unwrap();
    let text = String::from_utf8_lossy(appended(&input, &bytes));
    assert!(text.contains("/Type /XRef"), "flujo de referencias");
    assert!(!text.contains("\nxref\n"), "sin tabla clásica");
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn hybrid_and_previously_updated_files_stay_valid() {
    let q = qpdf_or_skip!();
    let d = dir();
    let plain = write(&d.path().join("doc.pdf"), &spec(1));
    for (input, is_hybrid) in [(hybrid(d.path()), true), (updated_before(&plain), false)] {
        qpdf_check(&q, &input);

        let outcome = sign(
            &q,
            &visible(
                1,
                Box2 {
                    x: 20.0,
                    y: 20.0,
                    w: 160.0,
                    h: 50.0,
                },
                false,
            ),
            &input,
        )
        .unwrap();
        let signed = single(&outcome);

        assert_signed(&q, &input, &signed, 1, "rsa2048.pfx");
        // Los híbridos (como los que guarda Word) los rechaza algún validador estricto: se avisa.
        let warned = outcome.notices.iter().any(|n| n.contains("validador"));
        assert_eq!(warned, is_hybrid, "{:?}", outcome.notices);
        fs::remove_file(signed).unwrap();
    }
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn linearized_input_is_signed() {
    let q = qpdf_or_skip!();
    let d = dir();
    let plain = write(&d.path().join("doc.pdf"), &spec(3));
    let input = plain.with_file_name("lineal.pdf");
    q.run(
        &[
            "--linearize".to_owned(),
            plain.to_str().unwrap().to_owned(),
            input.to_str().unwrap().to_owned(),
        ],
        &ctx(),
    )
    .unwrap();

    let signed = single(&sign(&q, &invisible(), &input).unwrap());

    assert_signed(&q, &input, &signed, 1, "rsa2048.pfx");
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn visible_signature_lands_where_seen_on_a_rotated_page() {
    let q = qpdf_or_skip!();
    let d = dir();
    let input = rotated(d.path());
    let stamp = quadrants(&d.path().join("sello.png"));
    // El visor ve 260 × 300.
    let at = Box2 {
        x: 40.0,
        y: 60.0,
        w: 160.0,
        h: 80.0,
    };

    let signed = single(
        &sign_with(
            &q,
            &visible(1, at, true),
            &input,
            &[&stamp],
            "rsa2048.pfx",
            PW,
        )
        .unwrap(),
    );

    assert_signed(&q, &input, &signed, 1, "rsa2048.pfx");
    let before = pdfium()
        .open(&input, None)
        .unwrap()
        .render_page(0, 520)
        .unwrap();
    let after = pdfium()
        .open(&signed, None)
        .unwrap()
        .render_page(0, 520)
        .unwrap();
    assert_eq!(before.dimensions(), (520, 600));
    let scale = 2.0;
    let mut changed = 0;
    let (mut red, mut green, mut blue) = (Vec::new(), Vec::new(), Vec::new());
    for (x, y, p) in after.enumerate_pixels() {
        let q = before.get_pixel(x, y);
        let differs = p.0.iter().zip(q.0).any(|(a, b)| a.abs_diff(b) > 40);
        if !differs {
            continue;
        }
        changed += 1;
        let (vx, vy) = (x as f32 / scale, y as f32 / scale);
        assert!(
            vx >= at.x - 1.5
                && vx <= at.x + at.w + 1.5
                && vy >= at.y - 1.5
                && vy <= at.y + at.h + 1.5,
            "cambió fuera del recuadro: {vx},{vy}"
        );
        match p.0 {
            [r, g, b, _] if r > 200 && g < 60 && b < 60 => red.push((vx, vy)),
            [r, g, b, _] if g > 200 && r < 60 && b < 60 => green.push((vx, vy)),
            [r, g, b, _] if b > 200 && r < 60 && g < 60 => blue.push((vx, vy)),
            _ => {}
        }
    }
    assert!(changed > 500, "no se ve el recuadro");
    let center = |v: &[(f32, f32)]| {
        assert!(v.len() > 50, "falta un color del sello");
        let n = v.len() as f32;
        (
            v.iter().map(|p| p.0).sum::<f32>() / n,
            v.iter().map(|p| p.1).sum::<f32>() / n,
        )
    };
    let (r, g, b) = (center(&red), center(&green), center(&blue));
    // Derecho, como se ve: rojo a la izquierda del verde y encima del azul.
    assert!(r.0 < g.0 && (r.1 - g.1).abs() < 3.0, "{r:?} {g:?}");
    assert!(r.1 < b.1 && (r.0 - b.0).abs() < 3.0, "{r:?} {b:?}");

    // El nombre del firmante está en la apariencia.
    let doc = Document::load(&signed).unwrap();
    let encoded: String = "Prueba Seraphin RSA 2048"
        .bytes()
        .map(|b| format!("{b:02x}"))
        .collect();
    let found = doc.objects.values().any(|o| {
        o.as_stream().is_ok_and(|s| {
            let data = s
                .decompressed_content()
                .unwrap_or_else(|_| s.content.clone());
            String::from_utf8_lossy(&data)
                .to_lowercase()
                .contains(&encoded)
        })
    });
    assert!(found, "la apariencia no lleva el nombre");
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn second_signature_keeps_the_first_and_the_form_fields() {
    let q = qpdf_or_skip!();
    let d = dir();
    let mut s = spec(1);
    s.field = Some(common::Field {
        value: "hola",
        need_appearances: false,
        drawn: Some("hola"),
    });
    let input = write(&d.path().join("doc.pdf"), &s);
    let first = single(&sign(&q, &invisible(), &input).unwrap());
    assert_signed(&q, &input, &first, 1, "rsa2048.pfx");

    let outcome = sign_with(
        &q,
        &visible(
            1,
            Box2 {
                x: 100.0,
                y: 200.0,
                w: 150.0,
                h: 60.0,
            },
            false,
        ),
        &first,
        &[],
        "ec-p256.pfx",
        PW,
    )
    .unwrap();

    let second = single(&outcome);
    assert_signed(&q, &first, &second, 2, "ec-p256.pfx");
    // El campo de texto sigue en el formulario, con su valor.
    let doc = Document::load(&second).unwrap();
    let form = doc
        .dereference(doc.catalog().unwrap().get(b"AcroForm").unwrap())
        .unwrap()
        .1
        .as_dict()
        .unwrap();
    let fields = doc
        .dereference(form.get(b"Fields").unwrap())
        .unwrap()
        .1
        .as_array()
        .unwrap();
    assert_eq!(fields.len(), 3);
    // Los nombres de las firmas no se repiten.
    let names: std::collections::BTreeSet<Vec<u8>> = fields
        .iter()
        .map(|f| {
            doc.dereference(f)
                .unwrap()
                .1
                .as_dict()
                .unwrap()
                .get(b"T")
                .unwrap()
                .as_str()
                .unwrap()
                .to_vec()
        })
        .collect();
    assert_eq!(names.len(), 3);
    // Ningún aviso dice que la firma anterior deja de valer.
    assert!(
        !outcome
            .notices
            .iter()
            .any(|n| n.contains("deja de ser válida")),
        "{:?}",
        outcome.notices
    );
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn signed_pdfa_still_validates() {
    let q = qpdf_or_skip!();
    let Some(v) = verapdf() else { return };
    let d = dir();
    let plain = write(&d.path().join("doc.pdf"), &spec(2));
    let pdfa = single(&common::exec(&q, &DocOp::PdfA, &plain, None).unwrap());
    validate_2b(&v, &pdfa).unwrap();
    let stamp = quadrants(&d.path().join("sello.png"));

    let outcome = sign_with(
        &q,
        &visible(
            2,
            Box2 {
                x: 20.0,
                y: 20.0,
                w: 200.0,
                h: 70.0,
            },
            true,
        ),
        &pdfa,
        &[&stamp],
        "rsa2048.pfx",
        PW,
    )
    .unwrap();
    // Firmar conserva el PDF/A: ni se quita la marca ni se avisa.
    assert!(
        !outcome.notices.iter().any(|n| n.contains("«PDF a PDF/A»")),
        "{:?}",
        outcome.notices
    );
    let signed = single(&outcome);
    assert_signed(&q, &pdfa, &signed, 1, "rsa2048.pfx");
    if let Err(failed) = validate_2b(&v, &signed) {
        panic!("la copia firmada no es PDF/A-2b:\n{failed}");
    }
    let again = single(&sign(&q, &invisible(), &signed).unwrap());
    assert_signed(&q, &signed, &again, 2, "rsa2048.pfx");
    if let Err(failed) = validate_2b(&v, &again) {
        panic!("la segunda firma rompe PDF/A-2b:\n{failed}");
    }
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn encrypted_input_is_refused() {
    let q = qpdf_or_skip!();
    let d = dir();
    let plain = write(&d.path().join("doc.pdf"), &spec(1));
    for (file, user) in [("usuario.pdf", "abre"), ("propietario.pdf", "")] {
        let input = encrypt(&q, &plain, file, user, "duenio", &[]);

        let why = refused(sign(&q, &invisible(), &input), ErrorCode::Unsupported);

        assert!(why.contains("protegido"), "{why}");
    }
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn wrong_certificate_password_is_reported_without_echo() {
    let q = qpdf_or_skip!();
    let d = dir();
    let input = write(&d.path().join("doc.pdf"), &spec(1));
    let secret = "clave-equivocada-123";

    let e = sign_with(&q, &invisible(), &input, &[], "rsa2048.pfx", secret).unwrap_err();

    assert_eq!(e.code, ErrorCode::Password);
    assert!(!format!("{e:?} {e}").contains(secret));
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn certificate_and_request_never_print_the_password() {
    let certificate = Certificate::new(fixture("rsa2048.pfx"), Password::from(PW.to_owned()));
    let shown = format!("{certificate:?}");
    assert!(!shown.contains(PW), "{shown}");
    let request = Request {
        input: Path::new("x.pdf"),
        password: None,
        images: &[],
        pdfium: pdfium(),
        certificate: Some(&certificate),
    };
    assert!(!format!("{request:?}").contains(PW));
    let op = DocOp::DigitalSign {
        field: None,
        reason: Some("secreto-motivo".to_owned()),
        location: None,
    };
    assert!(!format!("{op:?}").contains("secreto-motivo"));
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn missing_certificate_is_refused() {
    let q = qpdf_or_skip!();
    let d = dir();
    let input = write(&d.path().join("doc.pdf"), &spec(1));
    let request = Request {
        input: &input,
        password: None,
        images: &[],
        pdfium: pdfium(),
        certificate: None,
    };

    let e = run(
        &q,
        &invisible(),
        &request,
        &OutputTarget::NextToInput,
        &ctx(),
    )
    .unwrap_err();

    assert_eq!(e.code, ErrorCode::Unsupported);
    assert_eq!(listing(d.path()), ["doc.pdf"]);
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn damaged_input_is_refused() {
    let q = qpdf_or_skip!();
    let d = dir();
    let input = write(&d.path().join("doc.pdf"), &spec(1));
    let mut bytes = fs::read(&input).unwrap();
    // Desplaza todo: las posiciones de la tabla dejan de valer.
    bytes.splice(9..9, b"%%%%%%%%%%%%\n".iter().copied());
    fs::write(&input, bytes).unwrap();

    let why = refused(sign(&q, &invisible(), &input), ErrorCode::Unsupported);

    assert!(why.contains("dañado") || why.contains("errores"), "{why}");
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn bad_fields_are_refused_before_opening_anything() {
    let q = qpdf_or_skip!();
    let d = dir();
    let input = write(&d.path().join("doc.pdf"), &spec(1));
    let line = DocOp::DigitalSign {
        field: Some(Placed {
            page: 1,
            element: Element::Line {
                from: [0.0, 0.0],
                to: [10.0, 10.0],
                color: sp_docops::Rgb(0, 0, 0),
                width: 1.0,
                arrow: false,
            },
        }),
        reason: None,
        location: None,
    };
    refused(sign(&q, &line, &input), ErrorCode::Unsupported);
    let tiny = visible(
        1,
        Box2 {
            x: 0.0,
            y: 0.0,
            w: 4.0,
            h: 2.0,
        },
        false,
    );
    refused(sign(&q, &tiny, &input), ErrorCode::Unsupported);
    let far = visible(
        5,
        Box2 {
            x: 0.0,
            y: 0.0,
            w: 150.0,
            h: 50.0,
        },
        false,
    );
    let why = refused(sign(&q, &far, &input), ErrorCode::Unsupported);
    assert!(why.contains('5'), "{why}");
    let long_reason = DocOp::DigitalSign {
        field: Some(Placed {
            page: 1,
            element: Element::Rect {
                at: Box2 {
                    x: 0.0,
                    y: 0.0,
                    w: 150.0,
                    h: 50.0,
                },
                stroke: None,
                fill: None,
                width: 0.0,
            },
        }),
        reason: Some("x".repeat(400)),
        location: None,
    };
    refused(sign(&q, &long_reason, &input), ErrorCode::Unsupported);
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn expired_certificate_signs_with_a_notice() {
    let q = qpdf_or_skip!();
    let d = dir();
    let input = write(&d.path().join("doc.pdf"), &spec(1));

    let outcome = sign_with(&q, &invisible(), &input, &[], "caducado.pfx", PW).unwrap();

    assert_signed(&q, &input, &single(&outcome), 1, "caducado.pfx");
    assert!(
        outcome.notices.iter().any(|n| n.contains("caduc")),
        "{:?}",
        outcome.notices
    );
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn deserializes_the_operation() {
    let op: DocOp = serde_json::from_str(
        r#"{"op":"digital_sign","field":{"page":2,"element":{"type":"image","at":{"x":1,"y":2,"w":150,"h":60},"source":0}},"reason":"Conforme","location":null}"#,
    )
    .unwrap();
    assert!(matches!(
        op,
        DocOp::DigitalSign {
            field: Some(Placed { page: 2, .. }),
            ..
        }
    ));
    let op: DocOp = serde_json::from_str(r#"{"op":"digital_sign"}"#).unwrap();
    assert!(matches!(
        op,
        DocOp::DigitalSign {
            field: None,
            reason: None,
            location: None
        }
    ));
}

// --- Ronda de arreglos 1 -----------------------------------------------------------------------

/// Un PDF con tabla clásica hecho a mano, sin `/ID`: catálogo (con `catalog` dentro), páginas y una
/// página de 300 × 300; después los objetos `extra` desde el 4 (`None` = entrada `n` con posición 0).
fn handmade(dir: &Path, name: &str, catalog: &str, extra: &[Option<String>]) -> PathBuf {
    let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    let root = format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>");
    obj(&mut out, &mut offsets, 1, root.as_bytes());
    obj(
        &mut out,
        &mut offsets,
        2,
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    );
    obj(
        &mut out,
        &mut offsets,
        3,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources << >> >>",
    );
    let mut entries: Vec<usize> = offsets.iter().map(|o| o.1).collect();
    for (i, body) in extra.iter().enumerate() {
        match body {
            Some(body) => {
                obj(&mut out, &mut offsets, 4 + i as u32, body.as_bytes());
                entries.push(offsets.last().unwrap().1);
            }
            None => entries.push(0),
        }
    }
    let table = out.len();
    let size = entries.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for at in entries {
        out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n").as_bytes(),
    );
    let path = dir.join(name);
    fs::write(&path, out).unwrap();
    path
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn benign_warning_offset_zero_does_not_stop_signing() {
    let q = qpdf_or_skip!();
    let d = dir();
    let input = handmade(d.path(), "cero.pdf", "", &[None]);
    assert!(
        warnings(&q, &input).iter().any(|w| w.contains("offset 0")),
        "{:?}",
        warnings(&q, &input)
    );

    let op = visible(
        1,
        Box2 {
            x: 20.0,
            y: 20.0,
            w: 160.0,
            h: 50.0,
        },
        false,
    );
    let signed = single(&sign(&q, &op, &input).unwrap());

    assert_signed_with(&q, &input, &signed, 1, "rsa2048.pfx", false);
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn linearized_file_with_hint_mismatch_is_signed() {
    let q = qpdf_or_skip!();
    let d = dir();
    let plain = write(&d.path().join("doc.pdf"), &spec(3));
    let linear = rewritten(&q, &plain, "lineal.pdf", "--linearize");
    // `/E` (fin de la primera página) con otro valor del mismo número de cifras.
    let mut bytes = fs::read(&linear).unwrap();
    // Por bytes: la línea binaria tras la cabecera no es UTF-8.
    let start = bytes.windows(3).position(|w| w == b"/E ").unwrap() + 3;
    let digits = bytes[start..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    let value: usize = std::str::from_utf8(&bytes[start..start + digits])
        .unwrap()
        .parse()
        .unwrap();
    let changed = if (value - 7).to_string().len() == digits {
        value - 7
    } else {
        value + 7
    };
    bytes[start..start + digits].copy_from_slice(changed.to_string().as_bytes());
    let input = d.path().join("pistas.pdf");
    fs::write(&input, bytes).unwrap();
    assert!(
        warnings(&q, &input).iter().any(|w| w.contains("mismatch")),
        "{:?}",
        warnings(&q, &input)
    );

    let signed = single(&sign(&q, &invisible(), &input).unwrap());

    assert_signed(&q, &input, &signed, 1, "rsa2048.pfx");
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn certified_pdfs_are_refused() {
    let q = qpdf_or_skip!();
    let d = dir();
    for p in [1, 2] {
        let certification = format!(
            "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /Contents <00> /ByteRange [0 0 0 0] /Reference [<< /Type /SigRef /TransformMethod /DocMDP /TransformParams << /Type /TransformParams /P {p} /V /1.2 >> >>] >>"
        );
        let input = handmade(
            d.path(),
            &format!("certificado{p}.pdf"),
            "/Perms << /DocMDP 4 0 R >>",
            &[Some(certification)],
        );
        qpdf_check(&q, &input);

        let why = refused(sign(&q, &invisible(), &input), ErrorCode::Unsupported);

        assert!(why.contains("certificado"), "{why}");
    }
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn file_without_id_gets_one() {
    let q = qpdf_or_skip!();
    let d = dir();
    let input = handmade(d.path(), "sinid.pdf", "", &[]);
    assert!(!String::from_utf8_lossy(&fs::read(&input).unwrap()).contains("/ID"));

    let signed = single(&sign(&q, &invisible(), &input).unwrap());

    assert_signed(&q, &input, &signed, 1, "rsa2048.pfx");
    let bytes = fs::read(&signed).unwrap();
    let tail = String::from_utf8_lossy(appended(&input, &bytes)).into_owned();
    let trailer = &tail[tail.rfind("trailer").unwrap()..];
    assert!(trailer.contains("/ID [<"), "{trailer}");
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn junk_before_the_header_is_refused_clearly() {
    let q = qpdf_or_skip!();
    let d = dir();
    let plain = write(&d.path().join("doc.pdf"), &spec(1));
    let mut bytes = b"basura\n".to_vec();
    bytes.extend(fs::read(&plain).unwrap());
    let input = d.path().join("basura.pdf");
    fs::write(&input, bytes).unwrap();

    let why = refused(sign(&q, &invisible(), &input), ErrorCode::Unsupported);

    assert!(why.contains("antes de"), "{why}");
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn a_box_outside_the_page_is_refused() {
    let q = qpdf_or_skip!();
    let d = dir();
    let input = write(&d.path().join("doc.pdf"), &spec(1));
    for at in [
        Box2 {
            x: 250.0,
            y: 20.0,
            w: 160.0,
            h: 50.0,
        },
        Box2 {
            x: -10.0,
            y: 20.0,
            w: 160.0,
            h: 50.0,
        },
        Box2 {
            x: 20.0,
            y: 280.0,
            w: 160.0,
            h: 50.0,
        },
    ] {
        let why = refused(
            sign(&q, &visible(1, at, false), &input),
            ErrorCode::Unsupported,
        );
        assert!(why.contains("fuera"), "{why}");
    }
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn visible_signature_stays_small() {
    let q = qpdf_or_skip!();
    let d = dir();
    let input = write(&d.path().join("doc.pdf"), &spec(1));
    let stamp = quadrants(&d.path().join("sello.png"));
    let at = Box2 {
        x: 20.0,
        y: 20.0,
        w: 200.0,
        h: 70.0,
    };

    let signed = single(
        &sign_with(
            &q,
            &visible(1, at, true),
            &input,
            &[&stamp],
            "rsa2048.pfx",
            PW,
        )
        .unwrap(),
    );

    assert_signed(&q, &input, &signed, 1, "rsa2048.pfx");
    let added = fs::metadata(&signed).unwrap().len() - fs::metadata(&input).unwrap().len();
    assert!(added < 40_000, "la firma visible añade {added} bytes");
}

// --- PDF/A con perfil de salida CMYK y PDF/A-1b -------------------------------------------------

/// Un perfil ICC CMYK de impresora propio (v2.1, `prtr`, CMYK → Lab con una tabla `mft1`
/// mínima). No reproduce ninguna tinta real: solo sirve para las pruebas.
fn cmyk_profile() -> Vec<u8> {
    let fixed = |v: f64| ((v * 65536.0).round() as i32).to_be_bytes();
    let mut desc = b"desc\0\0\0\0".to_vec();
    let text = b"CMYK de prueba (Seraphin PDF)";
    desc.extend(u32::try_from(text.len() + 1).unwrap().to_be_bytes());
    desc.extend(text);
    desc.extend([0; 1 + 8 + 3 + 67]);
    let mut cprt = b"text\0\0\0\0".to_vec();
    cprt.extend(b"No copyright, use freely\0");
    let mut wtpt = b"XYZ \0\0\0\0".to_vec();
    for v in [0.9642, 1.0, 0.8249] {
        wtpt.extend(fixed(v));
    }
    // lut8: 4 entradas, 3 salidas, rejilla de 2 puntos.
    let mut lut = b"mft1\0\0\0\0".to_vec();
    lut.extend([4, 3, 2, 0]);
    for (i, _) in (0..9).enumerate() {
        lut.extend(fixed(if i % 4 == 0 { 1.0 } else { 0.0 }));
    }
    for _ in 0..4 {
        lut.extend((0..=255).map(|v| v as u8));
    }
    for corner in 0..16_u32 {
        // Cuanta más tinta, más oscuro (L*); a* y b* neutros.
        let inks = corner.count_ones();
        lut.extend([255 - (inks * 60).min(255) as u8, 128, 128]);
    }
    for _ in 0..3 {
        lut.extend((0..=255).map(|v| v as u8));
    }
    let tags: [(&[u8; 4], Vec<u8>); 4] = [
        (b"desc", desc),
        (b"cprt", cprt),
        (b"wtpt", wtpt),
        (b"A2B0", lut),
    ];
    let table_len = 4 + 12 * tags.len();
    let (mut table, mut data) = (Vec::new(), Vec::new());
    table.extend(u32::try_from(tags.len()).unwrap().to_be_bytes());
    for (signature, body) in &tags {
        while data.len() % 4 != 0 {
            data.push(0);
        }
        table.extend(*signature);
        table.extend(
            u32::try_from(128 + table_len + data.len())
                .unwrap()
                .to_be_bytes(),
        );
        table.extend(u32::try_from(body.len()).unwrap().to_be_bytes());
        data.extend(body);
    }
    while data.len() % 4 != 0 {
        data.push(0);
    }
    let mut p = Vec::new();
    p.extend(
        u32::try_from(128 + table_len + data.len())
            .unwrap()
            .to_be_bytes(),
    );
    p.extend([0; 4]);
    p.extend([0x02, 0x10, 0, 0]);
    p.extend(b"prtr");
    p.extend(b"CMYK");
    p.extend(b"Lab ");
    for v in [2026u16, 1, 1, 0, 0, 0] {
        p.extend(v.to_be_bytes());
    }
    p.extend(b"acsp");
    p.extend([0; 24]);
    p.extend([0; 4]);
    for v in [0.9642, 1.0, 0.8249] {
        p.extend(fixed(v));
    }
    p.extend([0; 48]);
    p.extend(table);
    p.extend(data);
    p
}

/// Un PDF/A-2b (de «PDF a PDF/A») cuyo perfil de salida es CMYK.
fn cmyk_pdfa(q: &Qpdf, dir: &Path) -> PathBuf {
    let plain = write(&dir.join("cmyk.pdf"), &spec(2));
    let mut d = Document::load(&plain).unwrap();
    let profile = d.add_object(Stream::new(dictionary! { "N" => 4 }, cmyk_profile()));
    let intent = d.add_object(dictionary! {
        "Type" => "OutputIntent", "S" => "GTS_PDFA1",
        "OutputConditionIdentifier" => lopdf::Object::string_literal("Custom"),
        "DestOutputProfile" => profile,
    });
    d.catalog_mut()
        .unwrap()
        .set("OutputIntents", vec![intent.into()]);
    d.save(&plain).unwrap();
    single(&common::exec(q, &DocOp::PdfA, &plain, None).unwrap())
}

/// Una copia de `pdfa` (PDF/A-2b) que es también PDF/A-1b: sin flujos de objetos ni de
/// referencias, versión 1.4 y el XMP diciendo parte 1.
fn as_pdfa_1b(q: &Qpdf, pdfa: &Path) -> PathBuf {
    let classic = pdfa.with_file_name("clasico.pdf");
    q.run(
        &[
            pdfa.to_str().unwrap().to_owned(),
            "--object-streams=disable".to_owned(),
            "--newline-before-endstream".to_owned(),
            "--force-version=1.4".to_owned(),
            classic.to_str().unwrap().to_owned(),
        ],
        &ctx(),
    )
    .unwrap();
    let mut bytes = fs::read(&classic).unwrap();
    let from = b"<pdfaid:part>2</pdfaid:part>";
    let at = bytes
        .windows(from.len())
        .position(|w| w == from)
        .expect("el XMP de la copia PDF/A");
    bytes[at + 13] = b'1';
    let out = pdfa.with_file_name("pdfa-1b.pdf");
    fs::write(&out, bytes).unwrap();
    fs::remove_file(classic).unwrap();
    out
}

fn sello_box() -> Box2 {
    Box2 {
        x: 20.0,
        y: 20.0,
        w: 200.0,
        h: 70.0,
    }
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn visible_signature_on_a_cmyk_pdfa_keeps_it_valid() {
    let q = qpdf_or_skip!();
    let Some(v) = verapdf() else { return };
    let d = dir();
    let pdfa = cmyk_pdfa(&q, d.path());
    validate_2b(&v, &pdfa).expect("el PDF/A CMYK de partida no es válido");
    let stamp = quadrants(&d.path().join("sello.png"));
    let transparent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/img/paleta-transparente.png");

    for (op, images) in [
        (visible(1, sello_box(), false), vec![]),
        (visible(1, sello_box(), true), vec![stamp.as_path()]),
        (visible(1, sello_box(), true), vec![transparent.as_path()]),
    ] {
        let signed = single(&sign_with(&q, &op, &pdfa, &images, "rsa2048.pfx", PW).unwrap());
        assert_signed(&q, &pdfa, &signed, 1, "rsa2048.pfx");
        if let Err(failed) = validate_2b(&v, &signed) {
            panic!("la copia firmada no es PDF/A-2b:\n{failed}");
        }
        fs::remove_file(signed).unwrap();
    }
}

#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn visible_signature_on_a_pdfa_1b_has_no_transparency() {
    let q = qpdf_or_skip!();
    let Some(v) = verapdf() else { return };
    let d = dir();
    // Sin texto: las fuentes que incrusta «PDF a PDF/A» son de PDF/A-2 (con `/Differences`).
    let pdfa = single(&common::exec(&q, &DocOp::PdfA, &rotated(d.path()), None).unwrap());
    let one = as_pdfa_1b(&q, &pdfa);
    common::validate_as(&v, &one, "1b").expect("el PDF/A-1b de partida no es válido");
    let transparent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/img/paleta-transparente.png");

    let signed = single(
        &sign_with(
            &q,
            &visible(1, sello_box(), true),
            &one,
            &[&transparent],
            "rsa2048.pfx",
            PW,
        )
        .unwrap(),
    );
    assert_signed(&q, &one, &signed, 1, "rsa2048.pfx");
    if let Err(failed) = common::validate_as(&v, &signed, "1b") {
        panic!("la copia firmada no es PDF/A-1b:\n{failed}");
    }
}

/// Como «PDF a PDF/A»: más de 512 MiB no se firma (se cargaría entero en memoria).
#[test]
#[cfg_attr(
    not(any(windows, target_os = "macos")),
    ignore = "la firma con certificado (sp-sign) solo existe en Windows y macOS"
)]
fn too_large_input_is_refused_before_reading_it() {
    let q = qpdf_or_skip!();
    let d = dir();
    let input = write(&d.path().join("grande.pdf"), &spec(1));
    // Relleno al final (ceros: no se escriben de verdad).
    fs::OpenOptions::new()
        .write(true)
        .open(&input)
        .unwrap()
        .set_len(513 * 1024 * 1024)
        .unwrap();

    let e = sign(&q, &invisible(), &input).unwrap_err();

    assert_eq!(e.code, ErrorCode::TooLarge, "{e:?}");
    assert_eq!(listing(d.path()), ["grande.pdf"]);
}
