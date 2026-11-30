#![allow(clippy::unwrap_used)]

//! Barrido de carpetas temporales huérfanas, siempre sobre una raíz temporal falsa.

use std::fs;
use std::path::{Path, PathBuf};

use sp_core::{TempWorkspace, process_alive, sweep_stale_workspaces};

const PREFIXES: [&str; 3] = ["sp-ocr", "sp-ocr-pdf", "sp-reflow"];
const LIVE: u32 = 222;

fn alive(pid: u32) -> bool {
    pid == LIVE
}

/// Carpeta `name` dentro de `root` con un archivo dentro.
fn dir(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.join("sub")).unwrap();
    fs::write(path.join("sub/pagina.png"), b"contenido").unwrap();
    path
}

#[test]
fn removes_only_the_folders_of_dead_processes_with_those_prefixes() {
    let root = tempfile::tempdir().unwrap();
    let gone = [
        "sp-ocr-111-18af3c-0",
        "sp-ocr-pdf-111-18af3c-1",
        "sp-reflow-111-a-12",
    ]
    .map(|n| dir(root.path(), n));
    let kept = [
        // De un proceso vivo.
        "sp-ocr-222-18af3c-0",
        "sp-ocr-pdf-222-a-1",
        "sp-reflow-222-a-2",
        // Otros prefijos u otras formas de nombre.
        "sp-img-111-a-0",
        "sp-ocr-cancel-111-a-0",
        "sp-ocr-sin-modelos",
        "sp-ocr-111",
        "sp-ocr-111-a",
        "sp-ocr-111-zz-0",
        "sp-ocr-111-a-0x",
        "sp-ocr-111-a-0-copia",
        "sp-ocr-+111-a-0",
        "sp-ocr--a-0",
        "sp-ocr111-a-0",
        "xsp-ocr-111-a-0",
        "SP-OCR-111-a-0",
    ]
    .map(|n| dir(root.path(), n));
    // No se baja a subcarpetas.
    let nested = dir(&root.path().join("otra"), "sp-ocr-111-a-0");
    // Un archivo con el nombre de una carpeta huérfana no es una carpeta huérfana.
    let file = root.path().join("sp-ocr-111-a-3");
    fs::write(&file, b"x").unwrap();

    sweep_stale_workspaces(root.path(), &PREFIXES, &alive);

    for path in gone {
        assert!(!path.exists(), "debía borrarse {path:?}");
    }
    for path in kept {
        assert!(path.join("sub/pagina.png").is_file(), "se tocó {path:?}");
    }
    assert!(nested.join("sub/pagina.png").is_file());
    assert!(file.is_file());
}

#[test]
fn a_missing_root_is_not_an_error() {
    let root = tempfile::tempdir().unwrap();
    sweep_stale_workspaces(&root.path().join("no-existe"), &PREFIXES, &alive);
}

#[test]
fn the_names_of_temp_workspaces_are_recognised() {
    let root = tempfile::tempdir().unwrap();
    let paths = PREFIXES.map(|prefix| {
        let ws = TempWorkspace::new_in(root.path(), prefix).unwrap();
        let path = ws.path().to_path_buf();
        std::mem::forget(ws);
        path
    });
    // Las de este proceso (vivo) no se tocan.
    sweep_stale_workspaces(root.path(), &PREFIXES, &process_alive);
    assert!(paths.iter().all(|p| p.is_dir()));
    sweep_stale_workspaces(root.path(), &PREFIXES, &|_| false);
    assert!(paths.iter().all(|p| !p.exists()));
}

#[cfg(windows)]
fn junction(link: &Path, target: &Path) {
    let status = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "mklink /J");
}

#[cfg(windows)]
#[test]
fn junctions_are_never_followed() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let precious = outside.path().join("documento.pdf");
    fs::write(&precious, b"del usuario").unwrap();

    // Una unión con nombre de carpeta huérfana: ni se sigue ni se toca.
    let link = root.path().join("sp-ocr-111-a-9");
    junction(&link, outside.path());
    // Una carpeta huérfana con una unión dentro: se borra sin entrar en el destino.
    let stale = dir(root.path(), "sp-reflow-111-a-0");
    junction(&stale.join("sub").join("enlace"), outside.path());

    sweep_stale_workspaces(root.path(), &PREFIXES, &alive);

    assert_eq!(fs::read(&precious).unwrap(), b"del usuario");
    assert!(link.symlink_metadata().is_ok(), "la unión sigue ahí");
    assert!(!stale.exists());
    // Que el `tempdir` no se borre a través de la unión.
    fs::remove_dir(&link).unwrap();
}

#[test]
fn process_alive_tells_running_from_finished() {
    assert!(process_alive(std::process::id()));
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--list", "--quiet"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    child.wait().unwrap();
    // Aunque `child` conserve el manejador, el proceso ya terminó.
    assert!(!process_alive(child.id()));
}
