#![allow(clippy::unwrap_used)]

use sp_core::{
    CancelToken, ErrorCode, OutputTarget, SpError, TempWorkspace, create_output, output_path,
};
use std::path::Path;
use strum::IntoEnumIterator;

#[test]
fn next_to_input_keeps_stem_and_adds_suffix() {
    let p = output_path(
        Path::new(r"C:\d\Tesis final (v2).pdf"),
        "-convertido",
        "docx",
        &OutputTarget::NextToInput,
    );
    assert_eq!(p, Path::new(r"C:\d\Tesis final (v2)-convertido.docx"));
}

#[test]
fn existing_file_gets_numbered_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("informe.pdf");
    let t = OutputTarget::NextToInput;
    std::fs::write(dir.path().join("informe-convertido.docx"), b"x").unwrap();
    assert_eq!(
        output_path(&input, "-convertido", "docx", &t),
        dir.path().join("informe-convertido (2).docx")
    );
    std::fs::write(dir.path().join("informe-convertido (2).docx"), b"x").unwrap();
    std::fs::write(dir.path().join("informe-convertido (3).docx"), b"x").unwrap();
    assert_eq!(
        output_path(&input, "-convertido", "docx", &t),
        dir.path().join("informe-convertido (4).docx")
    );
}

#[test]
fn folder_target_uses_that_folder() {
    let out = tempfile::tempdir().unwrap();
    // Entrada en otra carpeta (ruta válida en cualquier SO).
    let input = Path::new("d").join("informe.pdf");
    let p = output_path(
        &input,
        "-convertido",
        "docx",
        &OutputTarget::Folder(out.path().to_path_buf()),
    );
    assert_eq!(p, out.path().join("informe-convertido.docx"));
}

#[test]
fn temp_workspace_removed_on_drop() {
    let ws = TempWorkspace::new("sp-test").unwrap();
    let path = ws.path().to_path_buf();
    assert!(path.is_dir());
    drop(ws);
    assert!(!path.exists());
}

#[test]
fn cancel_token_flips_and_is_shared() {
    let t = CancelToken::new();
    let c = t.clone();
    assert!(t.check().is_ok());
    c.cancel();
    assert!(t.is_cancelled());
    assert_eq!(t.check().unwrap_err().code, ErrorCode::Cancelled);
}

#[test]
fn every_error_code_has_spanish_message() {
    for code in ErrorCode::iter() {
        let e = SpError::new(code);
        assert!(!e.message_es().is_empty(), "{code:?}");
    }
}

#[test]
fn error_code_serializes_snake_case() {
    let v = serde_json::to_string(&ErrorCode::EngineUnavailable).unwrap();
    assert_eq!(v, "\"engine_unavailable\"");
}

#[test]
fn temp_workspace_prefix_cannot_escape_temp_dir() {
    let ws = TempWorkspace::new(r"..\..\evil/x").unwrap();
    assert_eq!(ws.path().parent().unwrap(), std::env::temp_dir());
    assert!(ws.path().is_dir());
}

#[test]
fn create_output_numbers_names_and_never_touches_existing_files() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("informe.pdf");
    let t = OutputTarget::NextToInput;
    std::fs::write(dir.path().join("informe-convertido.docx"), b"ajeno").unwrap();
    let (p2, mut f2) = create_output(&input, "-convertido", "docx", &t).unwrap();
    assert_eq!(p2, dir.path().join("informe-convertido (2).docx"));
    f2.write_all(b"mio").unwrap();
    drop(f2);
    let (p3, _f3) = create_output(&input, "-convertido", "docx", &t).unwrap();
    assert_eq!(p3, dir.path().join("informe-convertido (3).docx"));
    assert_eq!(
        std::fs::read(dir.path().join("informe-convertido.docx")).unwrap(),
        b"ajeno"
    );
    assert_eq!(std::fs::read(&p2).unwrap(), b"mio");
}

#[test]
fn create_output_skips_a_directory_with_the_candidate_name() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("a.pdf");
    std::fs::create_dir(dir.path().join("a-x.png")).unwrap();
    let (p, _f) = create_output(&input, "-x", "png", &OutputTarget::NextToInput).unwrap();
    assert_eq!(p, dir.path().join("a-x (2).png"));
}

#[test]
fn create_output_is_atomic_under_concurrency() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("a.pdf");
    let target = OutputTarget::Folder(dir.path().to_path_buf());
    let mut paths: Vec<_> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..16)
            .map(|_| s.spawn(|| create_output(&input, "-c", "pdf", &target).unwrap().0))
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), 16);
}

#[test]
fn create_output_fails_with_io_when_the_folder_does_not_exist() {
    let dir = tempfile::tempdir().unwrap();
    let target = OutputTarget::Folder(dir.path().join("no-existe"));
    let err = create_output(Path::new("a.pdf"), "-c", "pdf", &target).unwrap_err();
    assert_eq!(err.code, ErrorCode::Io);
}
