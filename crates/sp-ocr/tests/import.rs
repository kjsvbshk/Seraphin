#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use sp_core::{CancelToken, ErrorCode, JobCtx, SpError};
use sp_ocr::{Lang, LangSource, Tesseract};

fn ctx() -> JobCtx {
    JobCtx::for_test(CancelToken::new())
}

/// Tesseract que no existe: sirve para lo que se rechaza antes de lanzarlo.
fn offline(user: &Path) -> Tesseract {
    Tesseract::new(&common::repo_root().join("no-existe"), user.to_path_buf())
}

/// Tesseract de `vendor/tesseract` con la carpeta de usuario dada (o `None` con `SKIP`).
fn real(user: &Path) -> Option<Tesseract> {
    let tess = Tesseract::new(
        &common::repo_root().join("vendor/tesseract"),
        user.to_path_buf(),
    );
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

fn noise(len: usize) -> Vec<u8> {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn unsupported(err: &SpError) -> &str {
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(err.user_detail);
    err.detail.as_deref().unwrap()
}

const NAME_HINT: &str = "El archivo debe llamarse como el idioma, por ejemplo deu.traineddata.";

#[test]
fn rejects_names_that_are_not_a_known_language() {
    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    let tess = offline(&user);
    for name in [
        "xxx.traineddata",
        "deu (1).traineddata",
        "osd.traineddata",
        "deu.txt",
        "Deu.traineddata",
        "deu.traineddata.tmp",
    ] {
        let file = write(tmp.path(), name, &noise(200 * 1024));
        let err = tess.import_language(&file, &ctx()).unwrap_err();
        assert_eq!(unsupported(&err), NAME_HINT, "{name}");
    }
    assert!(!user.exists(), "no se crea nada antes de validar");
}

#[test]
fn rejects_bad_sizes() {
    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    let tess = offline(&user);
    let small = write(tmp.path(), "deu.traineddata", &noise(100 * 1024 - 1));
    let err = tess.import_language(&small, &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    let big = tmp.path().join("big");
    fs::create_dir(&big).unwrap();
    let big = big.join("fra.traineddata");
    fs::File::create(&big)
        .unwrap()
        .set_len(100 * 1024 * 1024 + 1)
        .unwrap();
    let err = tess.import_language(&big, &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(!user.exists());
}

#[test]
fn rejects_relative_unc_missing_and_directories() {
    let tmp = tempfile::tempdir().unwrap();
    let tess = offline(&tmp.path().join("user"));
    for path in [
        Path::new("deu.traineddata"),
        Path::new(r"\\server\share\deu.traineddata"),
        &tmp.path().join("deu.traineddata"),
    ] {
        let err = tess.import_language(path, &ctx()).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported, "{path:?}");
    }
    let dir = tmp.path().join("fra.traineddata");
    fs::create_dir(&dir).unwrap();
    let err = tess.import_language(&dir, &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
}

#[test]
fn bundled_languages_are_never_replaced() {
    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    let tess = offline(&user);
    let file = write(tmp.path(), "spa.traineddata", &noise(200 * 1024));
    let err = tess.import_language(&file, &ctx()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(!user.exists());
}

#[test]
fn remove_refuses_bundled_and_ignores_absent() {
    let tmp = tempfile::tempdir().unwrap();
    let tess = offline(tmp.path());
    assert_eq!(
        tess.data().remove(Lang::Spa).unwrap_err().code,
        ErrorCode::Unsupported
    );
    assert_eq!(
        tess.data().remove(Lang::Eng).unwrap_err().code,
        ErrorCode::Unsupported
    );
    tess.data().remove(Lang::Deu).unwrap();
}

#[test]
fn remove_deletes_only_the_user_file() {
    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    fs::create_dir(&user).unwrap();
    write(&user, "por.traineddata", b"x");
    write(&user, "fra.traineddata", b"y");
    let tess = offline(&user);
    tess.data().remove(Lang::Por).unwrap();
    assert!(!user.join("por.traineddata").exists());
    assert!(user.join("fra.traineddata").exists());
}

#[test]
fn garbage_model_is_rejected_and_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    let Some(tess) = real(&user) else {
        return;
    };
    let file = write(tmp.path(), "deu.traineddata", &noise(200 * 1024));
    let err = tess.import_language(&file, &ctx()).unwrap_err();
    assert_eq!(
        unsupported(&err),
        "El archivo no es un modelo de idioma válido."
    );
    let left: Vec<_> = fs::read_dir(&user)
        .map(|rd| rd.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "quedó {left:?}");
    // La app sigue pudiendo reconocer con los idiomas incluidos.
    assert!(tess.probe().is_ok());
}

#[test]
fn concurrent_imports_of_one_language_publish_a_complete_model() {
    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    let Some(tess) = real(&user) else {
        return;
    };
    let spa =
        fs::read(common::repo_root().join("vendor/tesseract/tessdata/spa.traineddata")).unwrap();
    let file = write(tmp.path(), "por.traineddata", &spa);
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..3)
            .map(|_| s.spawn(|| tess.clone().import_language(&file, &ctx())))
            .collect();
        for h in handles {
            assert_eq!(h.join().unwrap().unwrap(), Lang::Por);
        }
    });
    assert_eq!(fs::read(user.join("por.traineddata")).unwrap(), spa);
    let left: Vec<_> = fs::read_dir(&user)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 1, "quedó {left:?}");
}

#[test]
fn an_import_cleans_the_stale_staging_of_every_language() {
    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    let Some(tess) = real(&user) else {
        return;
    };
    let stale = [".import-por-999999999-1", ".import-deu-999999999-0"].map(|name| {
        let dir = user.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("modelo"), b"x").unwrap();
        dir
    });
    let spa =
        fs::read(common::repo_root().join("vendor/tesseract/tessdata/spa.traineddata")).unwrap();
    let file = write(tmp.path(), "por.traineddata", &spa);
    tess.import_language(&file, &ctx()).unwrap();
    for dir in stale {
        assert!(!dir.exists(), "debía borrarse {dir:?}");
    }
}

#[test]
fn imports_and_removes_a_valid_model() {
    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    let Some(tess) = real(&user) else {
        return;
    };
    let spa =
        fs::read(common::repo_root().join("vendor/tesseract/tessdata/spa.traineddata")).unwrap();
    let file = write(tmp.path(), "por.traineddata", &spa);
    let lang = tess.import_language(&file, &ctx()).unwrap();
    assert_eq!(lang, Lang::Por);
    let source = |tess: &Tesseract| {
        tess.data()
            .statuses()
            .into_iter()
            .find(|s| s.code == "por")
            .unwrap()
            .source
    };
    assert_eq!(source(&tess), LangSource::User);
    assert_eq!(fs::read(&file).unwrap(), spa, "el original no cambia");
    assert!(!user.join("por.traineddata.tmp").exists());
    // Volver a importarlo reemplaza el del usuario.
    tess.import_language(&file, &ctx()).unwrap();
    tess.data().remove(Lang::Por).unwrap();
    assert_eq!(source(&tess), LangSource::Missing);
}

#[test]
#[cfg_attr(
    not(windows),
    ignore = "prueba la forma verbatim `\\\\?\\` de Windows, que no existe en otros sistemas"
)]
fn long_canonical_paths_are_local_disk_but_unc_is_not() {
    let tmp = tempfile::tempdir().unwrap();
    let tess = offline(&tmp.path().join("user"));
    let file = write(tmp.path(), "por.traineddata", b"corto");
    // La forma verbatim (`\\?\C:\...`) que da `canonicalize` con rutas de más de 260.
    let verbatim = fs::canonicalize(&file).unwrap();
    assert!(verbatim.to_string_lossy().starts_with(r"\\?\"));
    let err = tess.import_language(&verbatim, &ctx()).unwrap_err();
    // Pasa la comprobación de ruta y se rechaza más adelante, por el tamaño.
    assert_eq!(
        unsupported(&err),
        "El archivo no tiene el tamaño de un modelo de idioma."
    );
    for unc in [
        r"\\servidor\recurso\por.traineddata",
        r"\\?\UNC\servidor\recurso\por.traineddata",
        r"\\.\C:\por.traineddata",
    ] {
        let err = tess.import_language(Path::new(unc), &ctx()).unwrap_err();
        assert_eq!(
            unsupported(&err),
            "Elige un archivo de un disco local.",
            "{unc}"
        );
    }
}

#[test]
fn startup_sweep_removes_import_folders_of_dead_processes_only() {
    let tmp = tempfile::tempdir().unwrap();
    let user = tmp.path().join("user");
    let tess = offline(&user);
    // Sin la carpeta todavía no pasa nada.
    tess.sweep_stale_imports(&|_| false);
    let make = |name: &str| {
        let dir = user.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("modelo"), b"x").unwrap();
        dir
    };
    let gone = [".import-por-111-0", ".import-deu-111-7", ".import-resto"].map(make);
    let kept = [".import-fra-222-0", "import-por-111-0", "otra"].map(make);
    let model = write(&user, "por.traineddata", b"modelo");
    let file = write(&user, ".import-ita-111-0", b"no es carpeta");

    tess.sweep_stale_imports(&|pid| pid == 222);

    for dir in gone {
        assert!(!dir.exists(), "debía borrarse {dir:?}");
    }
    for dir in kept {
        assert!(dir.join("modelo").is_file(), "se tocó {dir:?}");
    }
    assert!(model.is_file() && file.is_file());
}
