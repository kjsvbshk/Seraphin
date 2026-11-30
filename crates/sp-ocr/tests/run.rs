#![allow(clippy::unwrap_used)]

mod common;

use sp_examples::Role;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;
use sp_core::{CancelToken, ErrorCode, JobCtx, TempWorkspace};
use sp_ocr::{
    BUNDLED, DEFAULT_LANGS, Lang, LangSource, MAX_LANGS, RecognizeOptions, Recognizer, TessData,
    Tesseract, parse_langs, render_for_ocr,
};

const MODELS: [&str; 4] = [
    "eng.traineddata",
    "spa.traineddata",
    "osd.traineddata",
    "pdf.ttf",
];

const OCR_ARGS: [&str; 8] = [
    "page.png",
    "stdout",
    "--tessdata-dir",
    ".",
    "-l",
    "spa",
    "--psm",
    "3",
];

fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

fn touch(dir: &Path, name: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join(name), name).unwrap();
}

/// Primera página de un PDF de `docs/examples` (solo lectura) como PNG en grises.
fn write_page_png(into: &Path, width_px: u32) {
    let pdf = sp_examples::get(Role::Cv2);
    let service = sp_pdf::test_service();
    let page = service
        .open(&pdf, None)
        .unwrap()
        .render_page(0, width_px)
        .unwrap();
    image::DynamicImage::ImageRgba8(page)
        .into_luma8()
        .save(into.join("page.png"))
        .unwrap();
}

#[test]
fn parse_langs_defaults_dedups_and_rejects() {
    assert_eq!(parse_langs(None).unwrap(), DEFAULT_LANGS.to_vec());
    assert_eq!(DEFAULT_LANGS, [Lang::Spa, Lang::Eng]);
    assert_eq!(MAX_LANGS, 3);
    assert_eq!(parse_langs(Some(&json!(["deu"]))).unwrap(), vec![Lang::Deu]);
    assert_eq!(
        parse_langs(Some(&json!(["spa", "spa"]))).unwrap(),
        vec![Lang::Spa]
    );
    assert_eq!(
        parse_langs(Some(&json!(["chi_sim", "eng", "spa"]))).unwrap(),
        vec![Lang::ChiSim, Lang::Eng, Lang::Spa]
    );
    for bad in [
        json!([]),
        json!(["xxx"]),
        json!(["../x"]),
        json!(["osd"]),
        json!(["spa", "eng", "deu", "fra"]),
        json!(["spa", 3]),
        json!("spa"),
        json!(null),
    ] {
        let err = parse_langs(Some(&bad)).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported, "{bad}");
        assert!(err.user_detail, "{bad}");
    }
    let too_many = parse_langs(Some(&json!(["spa", "eng", "deu", "fra"]))).unwrap_err();
    assert_eq!(
        too_many.detail.as_deref(),
        Some("Elige entre 1 y 3 idiomas de OCR.")
    );
    // Lo que viaja en el paquete no depende de cuáles se elijan por defecto.
    assert_eq!(BUNDLED, [Lang::Spa, Lang::Eng]);
}

#[test]
fn the_17_languages_have_distinct_round_trip_codes() {
    let codes: Vec<&str> = Lang::ALL.iter().map(|l| l.code()).collect();
    assert_eq!(
        codes.join(" "),
        "dan deu eng spa fra ita jpn kor nld pol por rus swe tur nor chi_sim chi_tra"
    );
    assert_eq!(codes.iter().collect::<HashSet<_>>().len(), 17);
    for l in Lang::ALL {
        assert_eq!(Lang::from_code(l.code()), Some(l));
        assert_eq!(serde_json::to_value(l).unwrap(), json!(l.code()));
        assert_eq!(serde_json::from_value::<Lang>(json!(l.code())).unwrap(), l);
    }
    let names: Vec<&str> = Lang::ALL.iter().map(|l| l.name_es()).collect();
    assert_eq!(
        names.join(", "),
        "Danés, Alemán, Inglés, Español, Francés, Italiano, Japonés, Coreano, Neerlandés, \
         Polaco, Portugués, Ruso, Sueco, Turco, Noruego, Chino simplificado, Chino tradicional"
    );
    assert_eq!(Lang::from_code("SPA"), None);
}

#[test]
fn statuses_report_bundled_user_and_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let data = TessData {
        bundled: tmp.path().join("bundled"),
        user: tmp.path().join("user"),
    };
    touch(&data.bundled, "spa.traineddata");
    touch(&data.bundled, "eng.traineddata");
    touch(&data.user, "eng.traineddata");
    touch(&data.user, "deu.traineddata");

    let statuses = data.statuses();

    assert_eq!(statuses.len(), 17);
    assert!(
        statuses
            .iter()
            .zip(Lang::ALL)
            .all(|(s, l)| s.code == l.code() && s.name == l.name_es())
    );
    let source = |code: &str| statuses.iter().find(|s| s.code == code).unwrap().source;
    assert_eq!(source("spa"), LangSource::Bundled);
    assert_eq!(source("deu"), LangSource::User);
    assert_eq!(source("fra"), LangSource::Missing);
    assert_eq!(source("eng"), LangSource::Bundled);
    assert_eq!(
        serde_json::to_value(&statuses[3]).unwrap(),
        json!({ "code": "spa", "name": "Español", "source": "bundled" })
    );
}

#[test]
fn stage_copies_models_osd_and_pdf_font() {
    let tmp = tempfile::tempdir().unwrap();
    let data = TessData {
        bundled: tmp.path().join("bundled"),
        user: tmp.path().join("user"),
    };
    for name in ["spa.traineddata", "osd.traineddata", "pdf.ttf"] {
        touch(&data.bundled, name);
    }
    touch(&data.user, "deu.traineddata");
    let work = tmp.path().join("work");
    fs::create_dir(&work).unwrap();

    data.stage(&[Lang::Spa, Lang::Deu], &work).unwrap();

    let mut names: Vec<String> = fs::read_dir(&work)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "deu.traineddata",
            "osd.traineddata",
            "pdf.ttf",
            "spa.traineddata"
        ]
    );
}

#[test]
fn stage_of_a_missing_language_names_it_for_the_user() {
    let tmp = tempfile::tempdir().unwrap();
    let data = TessData {
        bundled: tmp.path().join("bundled"),
        user: tmp.path().join("user"),
    };

    let err = data.stage(&[Lang::Fra], tmp.path()).unwrap_err();

    assert_eq!(err.code, ErrorCode::EngineUnavailable);
    assert!(err.user_detail);
    assert_eq!(
        err.detail.as_deref(),
        Some("Falta el idioma Francés. Instálalo en Ajustes.")
    );
}

#[test]
fn probe_requires_exe_and_bundled_models_in_either_layout() {
    for exe_dir in ["", "bin"] {
        let tmp = tempfile::tempdir().unwrap();
        let tess = || Tesseract::new(tmp.path(), tmp.path().join("user"));
        let tessdata = tmp.path().join("tessdata");
        assert!(tess().probe().is_err());
        for name in MODELS {
            touch(&tessdata, name);
        }
        let why = tess().probe().unwrap_err();
        let exe = format!("tesseract{}", std::env::consts::EXE_SUFFIX);
        assert!(why.contains(&exe), "{why}");
        touch(&tmp.path().join(exe_dir), &exe);

        assert_eq!(tess().probe(), Ok(()), "disposición {exe_dir:?}");
        assert_eq!(tess().data().bundled, tessdata);
        assert_eq!(tess().data().user, tmp.path().join("user"));
        for name in MODELS {
            fs::remove_file(tessdata.join(name)).unwrap();
            let why = tess().probe().unwrap_err();
            assert!(why.contains(name), "{why}");
            touch(&tessdata, name);
        }
    }
}

#[test]
fn runs_from_a_folder_with_accents_and_spaces() {
    let Some(tess) = common::tesseract() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("José año (1)");
    fs::create_dir(&work).unwrap();
    tess.data().stage(&[Lang::Spa], &work).unwrap();

    let out = tess
        .run_for_test(
            &work,
            &["--tessdata-dir", ".", "--list-langs"],
            &ctx(),
            Duration::from_secs(60),
        )
        .unwrap();

    assert_eq!(out.code, 0);
    assert!(
        out.stdout.lines().any(|l| l.trim() == "spa"),
        "{}",
        out.stdout
    );
}

#[test]
fn installed_layout_in_an_accented_folder_reads_a_page() {
    installed_layout_reads_a_page("Usuario José", "Escáner año (1)");
}

/// Caracteres que no existen en Windows-1252: no hay forma «ANSI» de escribir la ruta.
#[test]
fn installed_layout_outside_windows_1252_reads_a_page() {
    installed_layout_reads_a_page("Łukasz 日本", "Żółć 日本 (1)");
}

fn installed_layout_reads_a_page(user_dir: &str, work_dir: &str) {
    sp_examples::skip_unless!(Role::Cv2);
    let Some(vendor) = common::tesseract() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    // Como queda instalado: `tesseract.exe` junto a `tessdata/`, en el perfil del usuario.
    let install = tmp.path().join(user_dir).join("Seraphin PDF año");
    fs::create_dir_all(install.join("tessdata")).unwrap();
    fs::copy(
        common::repo_root()
            .join("vendor/tesseract/bin")
            .join(format!("tesseract{}", std::env::consts::EXE_SUFFIX)),
        install.join(format!("tesseract{}", std::env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    for name in MODELS {
        fs::copy(
            vendor.data().bundled.join(name),
            install.join("tessdata").join(name),
        )
        .unwrap();
    }
    let tess = Tesseract::new(&install, tmp.path().join("user"));
    tess.probe().unwrap();
    let work = tmp.path().join(work_dir);
    fs::create_dir(&work).unwrap();
    tess.data().stage(&[Lang::Spa], &work).unwrap();
    write_page_png(&work, 1240);

    let out = tess
        .run_for_test(&work, &OCR_ARGS, &ctx(), Duration::from_secs(120))
        .unwrap();

    assert_eq!(out.code, 0);
    let name = common::first_word(Role::Cv2);
    assert!(
        out.stdout.to_lowercase().contains(&name),
        "no se reconoció el nombre esperado"
    );
}

#[test]
fn cancel_kills_the_process() {
    sp_examples::skip_unless!(Role::Cv2);
    let Some(tess) = common::tesseract() else {
        return;
    };
    let ws = TempWorkspace::new("sp-ocr-cancel").unwrap();
    tess.data().stage(&[Lang::Spa], ws.path()).unwrap();
    write_page_png(ws.path(), 5000);
    let token = CancelToken::new();
    let job = JobCtx::for_test(token.clone());
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        token.cancel();
    });

    let start = Instant::now();
    let result = tess.run_for_test(ws.path(), &OCR_ARGS, &job, Duration::from_secs(120));
    let elapsed = start.elapsed();
    canceller.join().unwrap();

    assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
    assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
    // Con el proceso vivo, Windows no dejaría borrar su carpeta de trabajo.
    fs::remove_dir_all(ws.path()).unwrap();
}

#[test]
fn timeout_returns_timeout() {
    sp_examples::skip_unless!(Role::Cv2);
    let Some(tess) = common::tesseract() else {
        return;
    };
    let ws = TempWorkspace::new("sp-ocr-timeout").unwrap();
    tess.data().stage(&[Lang::Spa], ws.path()).unwrap();
    write_page_png(ws.path(), 5000);

    let own = tess.run_for_test(ws.path(), &OCR_ARGS, &ctx(), Duration::from_millis(1));
    assert_eq!(own.unwrap_err().code, ErrorCode::Timeout);

    // El plazo de la tarea manda si es menor que el de la llamada.
    let job = JobCtx::for_test_with_timeout(CancelToken::new(), Duration::from_millis(300));
    let start = Instant::now();
    let by_job = tess.run_for_test(ws.path(), &OCR_ARGS, &job, Duration::from_secs(120));
    assert_eq!(by_job.unwrap_err().code, ErrorCode::Timeout);
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    fs::remove_dir_all(ws.path()).unwrap();
}

#[test]
fn language_count_message_names_the_limit() {
    let err = parse_langs(Some(&json!([]))).unwrap_err();
    assert_eq!(
        err.detail,
        Some(format!(
            "Elige entre 1 y {} idiomas de OCR.",
            sp_ocr::MAX_LANGS
        ))
    );
}

/// Recursos de la aplicación: `SP_BUNDLE_RESOURCES=<dir>`, o `target/release` tras
/// `pnpm -C app tauri build`, y si no `vendor/` (como `bundled_libreoffice_converts`).
fn bundle_resources() -> (PathBuf, bool) {
    if let Some(dir) = std::env::var_os("SP_BUNDLE_RESOURCES") {
        return (PathBuf::from(dir), true);
    }
    let release = common::repo_root().join("target/release");
    if release
        .join("tesseract")
        .join(format!("tesseract{}", std::env::consts::EXE_SUFFIX))
        .is_file()
    {
        (release, true)
    } else {
        (common::repo_root().join("vendor"), false)
    }
}

/// La copia que empaqueta el instalador reconoce una página: orientación (`osd`), texto
/// (`spa`+`eng`) y capa de texto (`pdf.ttf`).
#[test]
fn bundled_tesseract_reads_text() {
    sp_examples::skip_unless!(Role::Cv2);
    let (resources, packaged) = bundle_resources();
    let dir = resources.join("tesseract");
    let user = tempfile::tempdir().unwrap();
    let tess = Tesseract::new(&dir, user.path().to_path_buf());
    if let Err(why) = tess.probe() {
        assert!(
            std::env::var_os("SP_REQUIRE_TESSERACT").is_none(),
            "SP_REQUIRE_TESSERACT=1 pero no hay Tesseract en {}: {why}",
            dir.display()
        );
        eprintln!("SKIP falta Tesseract en {}: {why}", dir.display());
        return;
    }
    eprintln!("Tesseract en {}", dir.display());
    if packaged {
        // Disposición instalada: el ejecutable suelto, sus modelos y las licencias.
        for file in MODELS.map(|m| format!("tessdata/{m}")) {
            assert!(dir.join(&file).is_file(), "falta {file}");
        }
        assert!(
            dir.join(format!("tesseract{}", std::env::consts::EXE_SUFFIX))
                .is_file()
        );
        let licenses = fs::read_dir(resources.join("licenses/tesseract")).unwrap();
        assert!(licenses.count() > 0, "faltan las licencias de Tesseract");
    }
    let service = sp_pdf::test_service();
    let pdf = common::example(Role::Cv2);
    let doc = service.open(&pdf, None).unwrap();
    let image = render_for_ocr(&doc, 0).unwrap();
    let options = RecognizeOptions {
        langs: DEFAULT_LANGS.to_vec(),
        text_pdf: true,
        timeout: Duration::from_secs(180),
    };

    let read = tess.recognize(&image, &options, &ctx()).unwrap();

    assert_eq!(read.rotation, 0);
    let name = common::first_word(Role::Cv2);
    assert!(
        read.words().any(|w| w.text.to_lowercase().contains(&name)),
        "no se reconoció el nombre esperado"
    );
    assert!(read.text_pdf.is_some_and(|pdf| pdf.starts_with(b"%PDF")));
}
