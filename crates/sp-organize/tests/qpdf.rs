//! Pruebas contra el `qpdf.exe` real de `vendor/qpdf/bin` (`scripts/fetch-qpdf.ps1`). Si falta se
//! saltan con una línea `SKIP`; con `SP_REQUIRE_QPDF=1` fallan.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use sp_core::{CancelToken, ErrorCode, JobCtx};
use sp_organize::Qpdf;

/// La versión que fija `scripts/fetch-qpdf.ps1`.
const VERSION: &str = "12.4.2";

fn vendor() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/qpdf/bin")
}

fn qpdf() -> Option<Qpdf> {
    if !vendor()
        .join(format!("qpdf{}", std::env::consts::EXE_SUFFIX))
        .is_file()
    {
        assert!(
            std::env::var_os("SP_REQUIRE_QPDF").is_none_or(|v| v != "1"),
            "SP_REQUIRE_QPDF=1 y no hay vendor/qpdf/bin/qpdf.exe"
        );
        eprintln!("SKIP: sin vendor/qpdf (scripts/fetch-qpdf.ps1)");
        return None;
    }
    Some(Qpdf::locate(&vendor()).unwrap())
}

/// Un `qpdf.exe` que no se puede ejecutar, para lo que debe fallar antes de lanzarlo.
fn fake_qpdf() -> (tempfile::TempDir, Qpdf) {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path()
            .join(format!("qpdf{}", std::env::consts::EXE_SUFFIX)),
        b"no es un ejecutable",
    )
    .unwrap();
    let qpdf = Qpdf::locate(tmp.path()).unwrap();
    (tmp, qpdf)
}

fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

fn args<const N: usize>(list: [&str; N]) -> Vec<String> {
    list.map(str::to_owned).to_vec()
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

/// PDF mínimo de una página, con su tabla `xref` correcta (qpdf no avisa de nada).
fn minimal_pdf() -> Vec<u8> {
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Resources<<>>>>",
    ];
    let mut pdf = b"%PDF-1.5\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let xref = pdf.len();
    pdf.extend(b"xref\n0 4\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    pdf.extend(format!("trailer\n<</Size 4/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n").bytes());
    pdf
}

fn write_pdf(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, minimal_pdf()).unwrap();
    path
}

fn show_pages(path: &Path, password: Option<&str>) -> Vec<String> {
    let mut list = Vec::new();
    if let Some(password) = password {
        list.push(format!("--password={password}"));
    }
    list.push("--show-npages".to_owned());
    list.push(text(path));
    list
}

fn pages(qpdf: &Qpdf, path: &Path, password: Option<&str>) -> String {
    let run = qpdf.run(&show_pages(path, password), &ctx()).unwrap();
    run.stdout.trim().to_owned()
}

fn encrypt(qpdf: &Qpdf, input: &Path, output: &Path, password: &str, bits: &str) {
    let mut list = args(["--allow-weak-crypto", "--encrypt"]);
    list.push(format!("--user-password={password}"));
    list.push("--owner-password=dueño".to_owned());
    list.push(format!("--bits={bits}"));
    list.push("--".to_owned());
    list.push(text(input));
    list.push(text(output));
    qpdf.run(&list, &ctx()).unwrap();
}

#[test]
fn locate_fails_without_exe() {
    let tmp = tempfile::tempdir().unwrap();

    let err = Qpdf::locate(tmp.path()).unwrap_err();

    assert_eq!(err.code, ErrorCode::EngineUnavailable);
    assert_eq!(
        err.detail,
        Some(format!("falta qpdf{}", std::env::consts::EXE_SUFFIX))
    );
}

#[test]
fn runs_version() {
    let Some(qpdf) = qpdf() else { return };

    let run = qpdf.run(&args(["--version"]), &ctx()).unwrap();

    let expected = format!("qpdf version {VERSION}");
    assert!(run.stdout.contains(&expected), "{}", run.stdout);
    assert!(!run.warnings);
}

/// Una orden de varios segundos: la misma página repetida 400 000 veces.
fn slow_job(dir: &Path) -> (Vec<String>, PathBuf) {
    let input = write_pdf(dir, "uno.pdf");
    let output = dir.join("enorme.pdf");
    let mut list = args(["--empty", "--pages"]);
    list.push(text(&input));
    list.push(vec!["1"; 400_000].join(","));
    list.push("--".to_owned());
    list.push(text(&output));
    (list, output)
}

#[test]
fn cancel_kills_process() {
    let Some(qpdf) = qpdf() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let (list, output) = slow_job(tmp.path());
    let cancel = CancelToken::new();
    let ctx = JobCtx::for_test(cancel.clone());
    let canceller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        cancel.cancel();
    });
    let start = Instant::now();

    let err = qpdf.run(&list, &ctx).unwrap_err();
    let took = start.elapsed();
    canceller.join().unwrap();

    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(took < Duration::from_secs(3), "{took:?}");
    // Muerto de verdad: el resultado no aparece ni crece después.
    let size = || fs::metadata(&output).map(|m| m.len()).ok();
    let before = size();
    thread::sleep(Duration::from_secs(3));
    assert_eq!(size(), before);
}

#[test]
fn job_timeout_stops_qpdf() {
    let Some(qpdf) = qpdf() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let (list, _) = slow_job(tmp.path());
    let ctx = JobCtx::for_test_with_timeout(CancelToken::new(), Duration::from_millis(300));

    let err = qpdf.run(&list, &ctx).unwrap_err();

    assert_eq!(err.code, ErrorCode::Timeout);
}

#[test]
fn wrong_password_maps_to_password() {
    let Some(qpdf) = qpdf() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let plain = write_pdf(tmp.path(), "claro.pdf");
    let secret = tmp.path().join("cifrado.pdf");
    encrypt(&qpdf, &plain, &secret, "correcta", "256");

    for password in [None, Some("equivocada")] {
        let err = qpdf
            .run(&show_pages(&secret, password), &ctx())
            .unwrap_err();

        assert_eq!(err.code, ErrorCode::Password, "{password:?}");
        let shown = err.to_string();
        assert!(!shown.contains("equivocada"), "{shown}");
        assert!(!shown.contains("cifrado"), "{shown}");
    }
    assert_eq!(pages(&qpdf, &secret, Some("correcta")), "1");
}

/// Contraseñas que se romperían si stdin no se leyera tal cual, en UTF-8 y línea a línea.
#[test]
fn passwords_reach_qpdf_verbatim() {
    let Some(qpdf) = qpdf() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let plain = write_pdf(tmp.path(), "claro.pdf");
    let passwords = [
        "contraseña 日本 😀",
        " con espacios ",
        "@arroba",
        r#"-guion="comillas" \barra"#,
    ];
    for (i, password) in passwords.into_iter().enumerate() {
        let secret = tmp.path().join(format!("{i}.pdf"));
        encrypt(&qpdf, &plain, &secret, password, "256");

        assert_eq!(pages(&qpdf, &secret, Some(password)), "1", "{i}");
        let trimmed = password.trim();
        if trimmed != password {
            let err = qpdf
                .run(&show_pages(&secret, Some(trimmed)), &ctx())
                .unwrap_err();
            assert_eq!(err.code, ErrorCode::Password, "{i}");
        }
    }
    // Cifrado antiguo (RC4 de 40 bits): usa el proveedor «legacy» de OpenSSL.
    let old = tmp.path().join("antiguo.pdf");
    encrypt(&qpdf, &plain, &old, "ñandú", "40");
    assert_eq!(pages(&qpdf, &old, Some("ñandú")), "1");
}

#[test]
fn damaged_maps_to_corrupt_pdf() {
    let Some(qpdf) = qpdf() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let whole = minimal_pdf();
    let cases: [(&str, &[u8]); 4] = [
        ("basura.pdf", b"esto no es un PDF"),
        ("vacio.pdf", b""),
        ("cortado.pdf", &whole[..30]),
        (
            "sin-paginas.pdf",
            b"%PDF-1.5\n1 0 obj\n<</Type/Catalog>>\nendobj\ntrailer\n<</Root 1 0 R>>\n%%EOF\n",
        ),
    ];
    for (name, bytes) in cases {
        let path = tmp.path().join(name);
        fs::write(&path, bytes).unwrap();

        let err = qpdf.run(&show_pages(&path, None), &ctx()).unwrap_err();

        assert_eq!(err.code, ErrorCode::CorruptPdf, "{name}");
        assert!(!err.to_string().contains(name), "{err}");
    }
}

#[test]
fn recovered_damage_reports_warnings() {
    let Some(qpdf) = qpdf() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("reparable.pdf");
    let broken = String::from_utf8(minimal_pdf())
        .unwrap()
        .replace("startxref\n", "startxref\n9");
    fs::write(&path, broken).unwrap();

    let run = qpdf.run(&show_pages(&path, None), &ctx()).unwrap();

    assert!(run.warnings);
    assert_eq!(run.stdout.trim(), "1");
}

#[test]
fn missing_file_maps_to_io_and_bad_option_to_engine_failed() {
    let Some(qpdf) = qpdf() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let missing = show_pages(&tmp.path().join("no-esta.pdf"), None);

    let io = qpdf.run(&missing, &ctx()).unwrap_err();
    let usage = qpdf.run(&args(["--no-existe"]), &ctx()).unwrap_err();

    assert_eq!(io.code, ErrorCode::Io);
    assert_eq!(usage.code, ErrorCode::EngineFailed);
}

/// Sin el ejecutable real: un argumento partido en líneas no llega ni a lanzar el proceso.
#[test]
fn argument_with_newline_is_rejected() {
    let (_tmp, qpdf) = fake_qpdf();

    for bad in [
        "--password=a\n--version",
        "--password=a\r",
        "--password=a\0b",
    ] {
        let err = qpdf.run(&args(["--show-npages", bad]), &ctx()).unwrap_err();

        assert_eq!(err.code, ErrorCode::Unsupported, "{bad:?}");
        assert!(err.user_detail);
        assert!(!err.to_string().contains("--password"), "{err}");
    }
}

#[test]
fn cancelled_before_start_runs_nothing() {
    let (_tmp, qpdf) = fake_qpdf();
    let cancel = CancelToken::new();
    cancel.cancel();

    let err = qpdf
        .run(&args(["--version"]), &JobCtx::for_test(cancel))
        .unwrap_err();

    assert_eq!(err.code, ErrorCode::Cancelled);
}

/// Review Focus 1: acentos, japonés, espacios, paréntesis y nombres que empiezan por `@` o `-` se
/// procesan como archivos, nunca como opciones ni como archivos de argumentos.
#[test]
fn non_ascii_and_at_paths() {
    let Some(qpdf) = qpdf() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("año 日本 (x)");
    fs::create_dir(&dir).unwrap();
    let names = [
        "informe ñandú (1).pdf",
        "日本語 テスト.pdf",
        "emoji 😀.pdf",
        "@arroba.pdf",
        "-guion.pdf",
        "--empty.pdf",
        " empieza con espacio.pdf",
    ];
    let inputs = names.map(|name| write_pdf(&dir, name));
    for input in &inputs {
        assert_eq!(pages(&qpdf, input, None), "1", "{}", input.display());
    }

    let output = dir.join("@-salida 合併.pdf");
    let mut list = args(["--empty", "--pages"]);
    for input in &inputs {
        list.push(text(input));
        list.push("1".to_owned());
    }
    list.push("--".to_owned());
    list.push(text(&output));
    let run = qpdf.run(&list, &ctx()).unwrap();

    assert!(!run.warnings);
    assert_eq!(pages(&qpdf, &output, None), names.len().to_string());
}

/// Las rutas canonicalizadas de Rust (`\\?\…`) sirven, y son la forma de pasar de 260 caracteres.
#[test]
#[cfg_attr(
    not(windows),
    ignore = "prueba la forma verbatim `\\\\?\\` de Windows, que no existe en otros sistemas"
)]
fn verbatim_paths_beyond_max_path() {
    let Some(qpdf) = qpdf() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let mut dir = fs::canonicalize(tmp.path()).unwrap();
    for _ in 0..4 {
        dir.push("carpeta larga ñ ".repeat(5).trim_end());
    }
    fs::create_dir_all(&dir).unwrap();
    let input = write_pdf(&dir, "entrada.pdf");
    assert!(text(&input).starts_with(r"\\?\"));
    assert!(text(&input).len() > 300);
    let output = dir.join("salida.pdf");

    qpdf.run(&[text(&input), text(&output)], &ctx()).unwrap();

    assert_eq!(pages(&qpdf, &output, None), "1");
}

/// Un PDF de `pages` páginas sin `/Resources`: `qpdf --check` avisa una vez por página.
fn pages_without_resources(dir: &Path, pages: usize) -> PathBuf {
    let mut pdf = b"%PDF-1.5\n".to_vec();
    let mut offsets = Vec::new();
    let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", i + 3)).collect();
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        format!("<</Type/Pages/Kids[{}]/Count {pages}>>", kids.join(" ")),
    ];
    objects
        .extend((0..pages).map(|_| "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>".to_owned()));
    for (i, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for offset in offsets {
        pdf.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    pdf.extend(
        format!(
            "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .bytes(),
    );
    let path = dir.join("sin-recursos.pdf");
    fs::write(&path, pdf).unwrap();
    path
}

/// `--check` con muchos avisos: `run` se queda con la cola (y lo dice); `run_check`, con todo.
#[test]
fn check_keeps_every_warning() {
    let Some(qpdf) = qpdf() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let input = pages_without_resources(tmp.path(), 400);
    let args = vec!["--check".to_owned(), text(&input)];

    let tail = qpdf.run(&args, &ctx()).unwrap();
    let full = qpdf.run_check(&args, &ctx()).unwrap();

    let count = |s: &str| s.lines().filter(|l| l.starts_with("WARNING")).count();
    assert!(tail.stderr_truncated);
    assert!(count(&tail.stderr) < 400, "{}", count(&tail.stderr));
    assert!(!full.stderr_truncated);
    assert_eq!(count(&full.stderr), 400, "{}", full.stderr.len());
}
