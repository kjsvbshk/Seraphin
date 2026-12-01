#![allow(clippy::unwrap_used)]

use seraphin_pdf_app_lib::instance::files_from_args;
use std::fs;
use std::path::PathBuf;

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| (*x).to_owned()).collect()
}

#[test]
fn absolute_path_with_spaces_is_kept_and_exe_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("a b");
    fs::create_dir(&sub).unwrap();
    let pdf = sub.join("x.pdf");
    fs::write(&pdf, b"%PDF-1.4").unwrap();
    let args = s(&["seraphin.exe", pdf.to_str().unwrap()]);
    assert_eq!(files_from_args(&args, dir.path()), vec![pdf]);
}

#[test]
fn the_first_element_is_the_executable_even_if_it_exists() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("seraphin.pdf");
    fs::write(&exe, b"x").unwrap();
    let args = s(&[exe.to_str().unwrap()]);
    assert!(files_from_args(&args, dir.path()).is_empty());
}

#[test]
fn relative_paths_resolve_against_cwd() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("rel.pdf"), b"%PDF-1.4").unwrap();
    let args = s(&["seraphin.exe", "rel.pdf"]);
    assert_eq!(
        files_from_args(&args, dir.path()),
        vec![dir.path().join("rel.pdf")]
    );
}

#[test]
fn flags_are_ignored_even_if_a_file_has_that_name() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("-x.pdf"), b"%PDF-1.4").unwrap();
    fs::write(dir.path().join("ok.pdf"), b"%PDF-1.4").unwrap();
    let args = s(&["seraphin.exe", "--flag", "-x.pdf", "ok.pdf"]);
    assert_eq!(
        files_from_args(&args, dir.path()),
        vec![dir.path().join("ok.pdf")]
    );
}

#[test]
fn missing_paths_and_directories_are_dropped_and_order_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("b.pdf"), b"x").unwrap();
    fs::write(dir.path().join("a.pdf"), b"x").unwrap();
    fs::create_dir(dir.path().join("carpeta.pdf")).unwrap();
    let args = s(&["seraphin.exe", "b.pdf", "nada.pdf", "carpeta.pdf", "a.pdf"]);
    let want: Vec<PathBuf> = ["b.pdf", "a.pdf"]
        .iter()
        .map(|n| dir.path().join(n))
        .collect();
    assert_eq!(files_from_args(&args, dir.path()), want);
}

#[test]
fn pending_files_are_queued_until_the_frontend_is_ready() {
    use seraphin_pdf_app_lib::instance::PendingFiles;
    use std::cell::RefCell;

    let p = PendingFiles::default();
    let emitted = RefCell::new(Vec::<Vec<String>>::new());
    p.deliver(vec!["a".into()], |f| emitted.borrow_mut().push(f));
    p.deliver(vec!["b".into()], |f| emitted.borrow_mut().push(f));
    assert!(
        emitted.borrow().is_empty(),
        "antes de estar listo se encola"
    );
    assert_eq!(p.take(), vec!["a", "b"]);
    assert!(p.take().is_empty());
    p.deliver(vec!["c".into()], |f| emitted.borrow_mut().push(f));
    p.deliver(vec![], |f| emitted.borrow_mut().push(f));
    assert_eq!(*emitted.borrow(), vec![vec!["c".to_owned()]]);
}

#[test]
fn only_valid_pdfs_reach_the_viewer() {
    use seraphin_pdf_app_lib::instance::pdfs_to_open;
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("ok.pdf");
    let txt = dir.path().join("no.txt");
    fs::write(&pdf, b"%PDF-1.4").unwrap();
    fs::write(&txt, b"x").unwrap();
    let got = pdfs_to_open(vec![txt, pdf]);
    assert_eq!(got.len(), 1);
    assert!(got[0].to_lowercase().ends_with("ok.pdf"));
}

#[cfg(unix)]
#[test]
fn unix_automounted_network_paths_are_rejected_by_shape_before_touching_the_disk() {
    use seraphin_pdf_app_lib::instance::scan_args;
    let dir = tempfile::tempdir().unwrap();
    let ok = dir.path().join("ok.pdf");
    fs::write(&ok, b"%PDF-1.4").unwrap();
    let args = s(&[
        "seraphin",
        "/net/seraphin-no-such-host/share/a.pdf",
        "/Network/Servers/seraphin-no-such-host/b.pdf",
        "/tmp/../net/seraphin-no-such-host/c.pdf",
        ok.to_str().unwrap(),
    ]);
    let t0 = std::time::Instant::now();
    let got = scan_args(&args, dir.path());
    assert!(
        t0.elapsed() < std::time::Duration::from_secs(2),
        "no debe consultar la red"
    );
    assert_eq!(got.files, vec![ok]);
    assert_eq!(got.network_rejected, 3);
}

#[cfg(windows)]
#[test]
fn network_paths_are_rejected_by_shape_before_touching_the_disk() {
    use seraphin_pdf_app_lib::instance::scan_args;
    let dir = tempfile::tempdir().unwrap();
    let ok = dir.path().join("ok.pdf");
    fs::write(&ok, b"%PDF-1.4").unwrap();
    let args = s(&[
        "seraphin.exe",
        r"\\seraphin-no-such-host\share\a.pdf",
        "//seraphin-no-such-host/share/b.pdf",
        r"\\?\UNC\seraphin-no-such-host\share\c.pdf",
        ok.to_str().unwrap(),
    ]);
    let t0 = std::time::Instant::now();
    let got = scan_args(&args, dir.path());
    assert!(
        t0.elapsed() < std::time::Duration::from_secs(2),
        "no debe consultar la red"
    );
    assert_eq!(got.files, vec![ok]);
    assert_eq!(got.network_rejected, 3);
}

#[test]
fn absolute_paths_still_work_with_an_empty_cwd_and_relative_ones_are_dropped_quietly() {
    use seraphin_pdf_app_lib::instance::scan_args;
    let dir = tempfile::tempdir().unwrap();
    let ok = dir.path().join("ok.pdf");
    fs::write(&ok, b"%PDF-1.4").unwrap();
    let args = s(&["seraphin.exe", ok.to_str().unwrap(), "relativo.pdf"]);
    let got = scan_args(&args, std::path::Path::new(""));
    assert_eq!(got.files, vec![ok]);
    assert_eq!(got.network_rejected, 0, "una ruta relativa no es de red");
}

#[test]
fn notices_are_queued_until_ready_deduplicated_and_then_direct() {
    use seraphin_pdf_app_lib::instance::{NETWORK_NOTICE, PendingFiles};
    use std::cell::RefCell;
    let p = PendingFiles::default();
    let direct = RefCell::new(Vec::<String>::new());
    p.deliver_notice(NETWORK_NOTICE, |n| direct.borrow_mut().push(n.to_owned()));
    p.deliver_notice(NETWORK_NOTICE, |n| direct.borrow_mut().push(n.to_owned()));
    assert!(direct.borrow().is_empty());
    let taken = p.take_all();
    assert_eq!(taken.notices, vec![NETWORK_NOTICE.to_owned()]);
    assert_eq!(NETWORK_NOTICE, "No se pueden abrir archivos de red.");
    p.deliver_notice(NETWORK_NOTICE, |n| direct.borrow_mut().push(n.to_owned()));
    assert_eq!(*direct.borrow(), vec![NETWORK_NOTICE.to_owned()]);
}
