#![allow(clippy::unwrap_used)]

//! La copia de LibreOffice que empaqueta el instalador convierte de verdad. Usa los recursos de
//! `target/release` (tras `pnpm -C app tauri build`, o `SP_BUNDLE_RESOURCES=<dir>`) si existen y,
//! si no, `vendor/`; ambos con el diseno `libreoffice/program/soffice.com`. Con
//! `SP_REQUIRE_LIBREOFFICE=1` la ausencia de LibreOffice hace fallar la prueba.

use sp_convert::{ConversionEngine, ConvertRequest, Format};
use sp_core::{CancelToken, JobCtx, OutputTarget};
use sp_office::{BUNDLED_SOFFICE_REL, LibreOfficeEngine, locate_soffice};
use sp_pdf::test_service;
use std::path::{Path, PathBuf};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn resource_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SP_BUNDLE_RESOURCES") {
        return PathBuf::from(dir);
    }
    let release = workspace().join("target/release");
    if release.join(BUNDLED_SOFFICE_REL).is_file() {
        release
    } else {
        workspace().join("vendor")
    }
}

#[test]
fn bundled_libreoffice_converts() {
    let res = resource_dir();
    let Some(soffice) = locate_soffice(Some(&res)) else {
        assert!(
            std::env::var_os("SP_REQUIRE_LIBREOFFICE").is_none(),
            "SP_REQUIRE_LIBREOFFICE=1 pero no hay LibreOffice en {}",
            res.display()
        );
        eprintln!("LibreOffice incluido no encontrado en {}", res.display());
        return;
    };
    // La copia incluida tiene prioridad sobre cualquier instalacion del sistema.
    assert!(soffice.starts_with(res.join("libreoffice")), "{soffice:?}");
    eprintln!("LibreOffice incluido: {}", soffice.display());

    let work = tempfile::tempdir().unwrap();
    let engine = LibreOfficeEngine::new(Some(soffice)).with_work_root(work.path());
    for ext in ["docx", "xlsx"] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join(format!("muestra.{ext}"));
        std::fs::copy(
            workspace().join(format!("tests/fixtures/office/muestra.{ext}")),
            &input,
        )
        .unwrap();
        let req = ConvertRequest {
            input,
            from: Format::from_path(Path::new(&format!("x.{ext}"))).unwrap(),
            to: Format::Pdf,
            options: serde_json::Value::Null,
            output: OutputTarget::NextToInput,
        };
        let out = engine
            .convert(&req, &JobCtx::for_test(CancelToken::new()))
            .unwrap();
        let text = test_service()
            .open(&out[0], None)
            .unwrap()
            .page_text(0)
            .unwrap();
        assert!(
            text.contains(&format!("Seraphin prueba {ext}")),
            "{ext}: {text:?}"
        );
    }
}

/// Nombres de archivo de componentes GPL (Poppler/xpdf) o restos que nunca deben empaquetarse.
fn forbidden(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("poppler") || n.contains("xpdf") || n.contains("pdfimport") || n.ends_with(".dmp")
}

fn find_forbidden(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if forbidden(&e.file_name().to_string_lossy()) {
            found.push(p.clone());
        }
        if p.is_dir() {
            find_forbidden(&p, found);
        }
    }
}

#[test]
fn bundled_libreoffice_has_no_gpl_pdf_import() {
    let lo = resource_dir().join("libreoffice");
    if !lo.is_dir() {
        assert!(
            std::env::var_os("SP_REQUIRE_LIBREOFFICE").is_none(),
            "SP_REQUIRE_LIBREOFFICE=1 pero no hay LibreOffice en {}",
            lo.display()
        );
        return;
    }
    let mut found = Vec::new();
    find_forbidden(&lo, &mut found);
    assert!(
        found.is_empty(),
        "Poppler/xpdfimport (GPL) o volcados en el paquete: {found:?}"
    );
}
