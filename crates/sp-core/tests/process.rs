#![allow(clippy::unwrap_used)]
#![cfg(windows)]

use sp_core::TreeGuard;
use std::os::windows::process::CommandExt;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MARKER: &str = "ALLOC_OK";

fn quiet(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    cmd
}

/// Cuántos procesos `ping.exe` hay vivos.
fn ping_count() -> usize {
    let out = quiet("tasklist")
        .args(["/FI", "IMAGENAME eq PING.EXE", "/NH"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.to_ascii_lowercase().starts_with("ping.exe"))
        .count()
}

/// Reserva `mb` MB y, si lo consigue, imprime el marcador. Mismo formato en ambas pruebas.
fn alloc_script(mb: u32) -> String {
    format!(
        "$ErrorActionPreference = 'Stop'; $a = New-Object byte[] {mb}MB; [void]$a.Length; \
         Write-Output '{MARKER}'; exit 0"
    )
}

fn run_limited(mb: u32, cap_bytes: usize) -> Output {
    let mut cmd = quiet("powershell");
    cmd.args(["-NoProfile", "-Command", &alloc_script(mb)]);
    let child = cmd.spawn().unwrap();
    let guard = TreeGuard::attach_limited(&child, cap_bytes);
    assert!(guard.is_active(), "el Job Object no se creó");
    let out = child.wait_with_output().unwrap();
    guard.reap();
    out
}

#[test]
fn kill_tree_kills_grandchildren() {
    let before = ping_count();
    let mut cmd = quiet("cmd");
    cmd.args(["/c", "ping", "-n", "30", "127.0.0.1"]);
    let mut child = cmd.spawn().unwrap();
    let guard = TreeGuard::attach(&child);
    assert!(guard.is_active());
    std::thread::sleep(Duration::from_millis(500));
    assert!(ping_count() > before, "el nieto ping no arrancó");

    let start = Instant::now();
    guard.kill_tree(&mut child);

    assert!(start.elapsed() < Duration::from_secs(6));
    assert!(child.try_wait().unwrap().is_some());
    assert_eq!(ping_count(), before, "el nieto ping sigue vivo");
}

#[test]
fn memory_limit_applies_only_when_exceeded() {
    // Control positivo: mismo guion, tope generoso (2 GB) y reserva pequeña.
    let ok = run_limited(20, 2 * 1024 * 1024 * 1024);
    assert_eq!(ok.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&ok.stdout).contains(MARKER));

    // Mismo guion con reserva de 600 MB bajo un tope de 200 MB: no llega al marcador.
    // `ProcessMemoryLimit` es memoria confirmada por proceso.
    let greedy = run_limited(600, 200 * 1024 * 1024);
    assert_ne!(greedy.status.code(), Some(0), "el límite no actuó");
    assert!(!String::from_utf8_lossy(&greedy.stdout).contains(MARKER));
}
