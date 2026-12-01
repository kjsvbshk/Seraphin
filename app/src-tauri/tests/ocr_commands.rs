#![allow(clippy::unwrap_used)]

use seraphin_pdf_app_lib::ocr_commands::{import_language, language_list, remove_language};
use seraphin_pdf_app_lib::resolve_vendor_dir;
use sp_convert::{EngineMode, Format, OcrEngine, ReflowEngine, Registry};
use sp_core::ErrorCode;
use sp_ocr::{LangSource, Tesseract};
use sp_pdf::PdfService;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn vendor(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../vendor")
        .join(name)
}

/// Tesseract de `vendor/tesseract` con la carpeta de modelos del usuario dada. Si falta,
/// imprime `SKIP` y devuelve `None`; con `SP_REQUIRE_TESSERACT` definida, la ausencia falla.
fn tesseract(user: &Path) -> Option<Tesseract> {
    let tess = Tesseract::new(&vendor("tesseract"), user.to_path_buf());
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

#[test]
fn language_list_reports_bundled_user_and_missing() {
    let user = tempfile::tempdir().unwrap();
    std::fs::write(user.path().join("fra.traineddata"), b"x").unwrap();
    let Some(tess) = tesseract(user.path()) else {
        return;
    };
    let langs = language_list(&tess);
    assert_eq!(langs.len(), 17);
    let source = |code: &str| langs.iter().find(|l| l.code == code).unwrap().source;
    assert_eq!(source("spa"), LangSource::Bundled);
    assert_eq!(source("eng"), LangSource::Bundled);
    assert_eq!(source("fra"), LangSource::User);
    assert_eq!(source("deu"), LangSource::Missing);
    // Lo que recibe el frontend: código, nombre y origen en snake_case.
    let json = serde_json::to_value(langs.iter().find(|l| l.code == "fra").unwrap()).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"code": "fra", "name": "Francés", "source": "user"})
    );
}

#[test]
fn tesseract_dir_resolves_to_vendor_in_debug_builds() {
    if !cfg!(debug_assertions) {
        eprintln!("SKIP solo en depuración");
        return;
    }
    if !vendor("tesseract").is_dir() {
        assert!(
            std::env::var_os("SP_REQUIRE_TESSERACT").is_none(),
            "SP_REQUIRE_TESSERACT=1 pero no hay vendor/tesseract"
        );
        eprintln!("SKIP falta vendor/tesseract");
        return;
    }
    let resources = tempfile::tempdir().unwrap();
    let dir = resolve_vendor_dir(resources.path(), "tesseract", "tesseract");
    assert!(dir.ends_with(Path::new("vendor").join("tesseract")));
}

#[test]
fn registry_routes_pdf_pairs_to_tesseract_and_reflow() {
    let pdf = Arc::new(PdfService::new(&vendor("pdfium/bin")).unwrap());
    let user = tempfile::tempdir().unwrap();
    // Sin Tesseract el registro sigue siendo válido: se comprueba su estado real.
    let tess = Arc::new(Tesseract::new(
        &vendor("tesseract"),
        user.path().to_path_buf(),
    ));
    let ready = tess.probe().is_ok();
    if !ready {
        assert!(
            std::env::var_os("SP_REQUIRE_TESSERACT").is_none(),
            "SP_REQUIRE_TESSERACT=1 pero Tesseract no está listo"
        );
        eprintln!("SKIP falta vendor/tesseract: se comprueba solo que queda no disponible");
    }
    let mut registry = Registry::new();
    registry.register(Arc::new(
        ReflowEngine::new(Arc::clone(&pdf)).with_ocr(Arc::clone(&tess) as _),
    ));
    registry.register(Arc::new(OcrEngine::new(pdf, tess as _)));
    registry.refresh();
    let caps = registry.capabilities();
    let engine = caps.engines.iter().find(|e| e.id == "tesseract").unwrap();
    assert_eq!(engine.availability == "ready", ready);
    let id = |to| {
        registry
            .select(Format::Pdf, to, EngineMode::Auto)
            .map(|e| e.id().as_str())
    };
    assert_eq!(id(Format::Docx).unwrap(), "reflow");
    if ready {
        assert_eq!(id(Format::Pdf).unwrap(), "tesseract");
    } else {
        assert!(id(Format::Pdf).is_err());
    }
}

#[test]
fn import_rejects_unc_relative_missing_and_wrong_extension() {
    let tmp = tempfile::tempdir().unwrap();
    let tess = Tesseract::new(&vendor("tesseract"), tmp.path().join("user"));
    let txt = tmp.path().join("deu.txt");
    std::fs::write(&txt, vec![1u8; 200 * 1024]).unwrap();
    let dir = tmp.path().join("fra.traineddata");
    std::fs::create_dir(&dir).unwrap();
    for path in [
        Path::new(r"\\server\share\deu.traineddata"),
        Path::new("deu.traineddata"),
        &tmp.path().join("nada.traineddata"),
        &txt,
        &dir,
    ] {
        let err = import_language(&tess, path).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported, "{path:?}");
    }
    assert!(!tmp.path().join("user").exists());
}

#[test]
fn import_with_a_wrong_name_is_rejected_with_a_user_message() {
    let tmp = tempfile::tempdir().unwrap();
    let tess = Tesseract::new(&vendor("tesseract"), tmp.path().join("user"));
    let file = tmp.path().join("xxx.traineddata");
    std::fs::write(&file, vec![1u8; 200 * 1024]).unwrap();
    let err = import_language(&tess, &file).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(err.user_detail);
}

#[test]
fn import_with_a_wrong_extension_reaches_the_user_with_the_name_hint() {
    let tmp = tempfile::tempdir().unwrap();
    let tess = Tesseract::new(&vendor("tesseract"), tmp.path().join("user"));
    let file = tmp.path().join("deu.txt");
    std::fs::write(&file, vec![1u8; 200 * 1024]).unwrap();
    let err = import_language(&tess, &file).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(err.user_detail);
    assert_eq!(
        err.detail.as_deref(),
        Some("El archivo debe llamarse como el idioma, por ejemplo deu.traineddata.")
    );
}

#[test]
fn remove_rejects_unknown_codes_and_bundled_languages() {
    let tmp = tempfile::tempdir().unwrap();
    let tess = Tesseract::new(&vendor("tesseract"), tmp.path().to_path_buf());
    for code in ["xxx", "../spa", "", "osd", "spa", "eng"] {
        let err = remove_language(&tess, code).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported, "{code}");
    }
    // Quitar uno que no está devuelve la lista.
    assert_eq!(remove_language(&tess, "deu").unwrap().len(), 17);
}

#[test]
fn import_then_remove_updates_the_language_list() {
    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    let Some(tess) = tesseract(&user) else {
        return;
    };
    let spa = std::fs::read(vendor("tesseract/tessdata/spa.traineddata")).unwrap();
    let file = tmp.path().join("por.traineddata");
    std::fs::write(&file, &spa).unwrap();
    let source =
        |langs: &[sp_ocr::LangStatus]| langs.iter().find(|l| l.code == "por").unwrap().source;
    assert_eq!(
        source(&import_language(&tess, &file).unwrap()),
        LangSource::User
    );
    assert_eq!(
        source(&remove_language(&tess, "por").unwrap()),
        LangSource::Missing
    );
    assert_eq!(std::fs::read(&file).unwrap(), spa);
}

#[test]
fn startup_sweep_covers_the_document_temporaries_and_the_stale_imports() {
    // Raíz temporal falsa: nunca la del sistema.
    let temp = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    // Ningún proceso puede tener este PID.
    let dead = u32::MAX - 1;
    let own = std::process::id();
    let make = |root: &Path, name: String| {
        let dir = root.join(name);
        std::fs::create_dir(&dir).unwrap();
        dir
    };
    let prefixes = [
        "sp-ocr",
        "sp-ocr-pdf",
        "sp-reflow",
        "sp-office",
        "sp-img",
        "sp-heic",
        "sp-zip",
        "sp-web",
        "sp-pages",
        "sp-organize",
        "sp-docops",
        "sp-docops-sig",
    ];
    let gone: Vec<_> = prefixes
        .iter()
        .map(|p| make(temp.path(), format!("{p}-{dead}-ab-0")))
        .chain([make(user.path(), format!(".import-por-{dead}-0"))])
        .collect();
    let kept: Vec<_> = prefixes
        .iter()
        .map(|p| make(temp.path(), format!("{p}-{own}-ab-0")))
        .chain([
            // Otras formas de nombre no son de la aplicación.
            make(temp.path(), format!("sp-corpus-out-{dead}")),
            make(temp.path(), format!("sp-otro-{dead}-ab-0")),
            make(temp.path(), format!("sp-office-{dead}")),
            make(user.path(), format!(".import-por-{own}-0")),
        ])
        .collect();
    let tess = Tesseract::new(&vendor("tesseract"), user.path().to_path_buf());

    seraphin_pdf_app_lib::sweep_leftovers(temp.path(), &tess);

    for dir in gone {
        assert!(!dir.exists(), "debía borrarse {dir:?}");
    }
    for dir in kept {
        assert!(dir.is_dir(), "se tocó {dir:?}");
    }
}
