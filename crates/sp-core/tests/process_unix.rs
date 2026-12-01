//! `TreeGuard` y `process_alive` en Unix (grupos de procesos). Lo que usa libproc (vigilante de
//! memoria, barrido de huérfanos) solo corre en macOS.
#![allow(clippy::unwrap_used)]
#![cfg(unix)]

use sp_core::{TreeGuard, process_alive};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn quiet(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

/// `sh` que deja un nieto `sleep 30` y escribe su pid en `pidfile`; en su propio grupo.
fn shell_with_grandchild(pidfile: &Path) -> Child {
    let mut cmd = quiet("sh");
    cmd.args([
        "-c",
        &format!("sleep 30 & echo $! > '{}'; wait", pidfile.display()),
    ]);
    TreeGuard::configure(&mut cmd);
    cmd.spawn().unwrap()
}

fn read_pid(pidfile: &Path) -> u32 {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if let Ok(s) = std::fs::read_to_string(pidfile)
            && let Ok(pid) = s.trim().parse()
        {
            return pid;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("el nieto no arrancó");
}

/// Espera (acotado) a que `pid` deje de existir: lo recoge launchd/init, no nosotros.
fn gone_within(pid: u32, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if !process_alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn process_alive_tells_running_from_finished_and_other_users() {
    assert!(process_alive(std::process::id()));
    // launchd/init existe aunque no sea nuestro (EPERM): vivo.
    assert!(process_alive(1));
    let mut child = quiet("true").spawn().unwrap();
    child.wait().unwrap();
    assert!(!process_alive(child.id()));
}

#[test]
fn kill_tree_kills_grandchildren() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("nieto");
    let mut child = shell_with_grandchild(&pidfile);
    let guard = TreeGuard::attach(&child);
    assert!(guard.is_active());
    let grandchild = read_pid(&pidfile);
    assert!(process_alive(grandchild));

    let start = Instant::now();
    guard.kill_tree(&mut child);
    assert!(start.elapsed() < Duration::from_secs(6));
    assert!(child.try_wait().unwrap().is_some());
    assert!(
        gone_within(grandchild, Duration::from_secs(5)),
        "el nieto sigue vivo"
    );
}

#[test]
fn dropping_the_guard_kills_the_group() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("nieto");
    let mut child = shell_with_grandchild(&pidfile);
    let guard = TreeGuard::attach(&child);
    let grandchild = read_pid(&pidfile);
    drop(guard);
    let status = child.wait().unwrap();
    assert!(!status.success());
    assert!(
        gone_within(grandchild, Duration::from_secs(5)),
        "el nieto sigue vivo"
    );
}

#[test]
fn reap_after_a_normal_exit_kills_leftovers() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("nieto");
    // El padre sale enseguida y deja al nieto en el grupo.
    let mut cmd = quiet("sh");
    cmd.args([
        "-c",
        &format!("sleep 30 & echo $! > '{}'", pidfile.display()),
    ]);
    TreeGuard::configure(&mut cmd);
    let mut child = cmd.spawn().unwrap();
    let guard = TreeGuard::attach(&child);
    let grandchild = read_pid(&pidfile);
    assert!(child.wait().unwrap().success());
    guard.reap();
    assert!(
        gone_within(grandchild, Duration::from_secs(5)),
        "el nieto sigue vivo"
    );
}

#[test]
fn without_configure_the_guard_is_inactive_and_kills_only_the_child() {
    let mut child = quiet("sleep").arg("30").spawn().unwrap();
    let guard = TreeGuard::attach(&child);
    assert!(!guard.is_active(), "el hijo comparte nuestro grupo");
    guard.kill_tree(&mut child);
    assert!(child.try_wait().unwrap().is_some());
    // Seguimos vivos: no se señaló nuestro propio grupo.
    assert!(process_alive(std::process::id()));
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use sp_core::sweep_orphan_process_groups;

    fn python() -> Option<Command> {
        let ok = quiet("python3")
            .args(["-c", "pass"])
            .status()
            .is_ok_and(|s| s.success());
        ok.then(|| quiet("python3"))
    }

    /// Reserva (y escribe) `mb` MB y espera 10 s; sale con 0 si nadie lo mata.
    fn run_limited(mb: u32, cap: usize) -> Option<(std::process::ExitStatus, bool, Duration)> {
        let mut cmd = python()?;
        cmd.args([
            "-c",
            &format!(
                "import time\na = b'x' * ({mb} * 1024 * 1024)\ntime.sleep(10 if {mb} > 100 else 0)"
            ),
        ]);
        TreeGuard::configure(&mut cmd);
        let start = Instant::now();
        let mut child = cmd.spawn().unwrap();
        let guard = TreeGuard::attach_limited(&child, cap);
        assert!(guard.is_active(), "el vigilante no arrancó");
        let status = child.wait().unwrap();
        guard.reap();
        Some((status, guard.memory_exceeded(), start.elapsed()))
    }

    #[test]
    fn memory_watch_kills_the_group_only_when_exceeded() {
        let Some((ok, exceeded, _)) = run_limited(20, 2 * 1024 * 1024 * 1024) else {
            // En CI no se puede saltar: sin esta prueba el vigilante no se comprueba nunca.
            assert!(
                std::env::var_os("CI").is_none(),
                "falta python3 en CI: la prueba del vigilante no puede saltarse"
            );
            eprintln!("SKIP: sin python3");
            return;
        };
        assert!(ok.success());
        assert!(!exceeded);

        let (greedy, exceeded, took) = run_limited(600, 200 * 1024 * 1024).unwrap();
        assert!(!greedy.success(), "el límite no actuó");
        assert!(exceeded);
        assert!(took < Duration::from_secs(8), "tardó {took:?}");
    }

    fn marker(owner: u32, pgid: u32) -> String {
        format!("sp-pgroup-{owner}-{pgid}")
    }

    #[test]
    fn startup_sweep_kills_orphan_groups_that_are_still_ours() {
        let mut cmd = quiet("sleep");
        cmd.arg("30");
        TreeGuard::configure(&mut cmd);
        let mut child = cmd.spawn().unwrap();
        let guard = TreeGuard::attach(&child);
        let pgid = child.id();
        let own = std::env::temp_dir().join(marker(std::process::id(), pgid));
        let text = std::fs::read_to_string(&own).expect("la guarda deja su marca");

        // Una marca de otra ejecución (ya muerta) con otro arranque: no es nuestro, no se mata.
        let root = tempfile::tempdir().unwrap();
        let dead = 999_999;
        let fake = root.path().join(marker(dead, pgid));
        let (start, exe) = text.split_once('\n').unwrap();
        let other_start = start.parse::<u64>().unwrap() + 1;
        std::fs::write(&fake, format!("{other_start}\n{exe}")).unwrap();
        sweep_orphan_process_groups(root.path(), &|_| false);
        assert!(child.try_wait().unwrap().is_none(), "mató un grupo ajeno");
        assert!(!fake.exists(), "la marca se borra igualmente");

        // Una marca de nuestro dueño vivo: no se toca.
        let live = root.path().join(marker(dead, pgid));
        std::fs::write(&live, &text).unwrap();
        sweep_orphan_process_groups(root.path(), &|_| true);
        assert!(child.try_wait().unwrap().is_none());
        assert!(live.exists());

        // La marca verdadera con el dueño muerto: se mata el grupo.
        sweep_orphan_process_groups(root.path(), &|_| false);
        let start = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break s;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "el huérfano sigue vivo"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(!status.success());
        assert!(!live.exists());

        drop(guard);
        assert!(!own.exists(), "la guarda borra su marca al soltarse");
    }

    /// `sh` que deja un `sleep 30` en el grupo y sale; se recoge al líder. Devuelve la guarda
    /// (para soltarla al final), el pid del nieto, el pgid y el texto de su marca.
    fn orphaned_group(dir: &Path) -> (TreeGuard, u32, u32, String) {
        let pidfile = dir.join("nieto");
        let mut cmd = quiet("sh");
        cmd.args([
            "-c",
            &format!("sleep 30 & echo $! > '{}'", pidfile.display()),
        ]);
        TreeGuard::configure(&mut cmd);
        let mut child = cmd.spawn().unwrap();
        let guard = TreeGuard::attach(&child);
        let pgid = child.id();
        let own = std::env::temp_dir().join(marker(std::process::id(), pgid));
        let text = std::fs::read_to_string(&own).expect("la guarda deja su marca");
        let grandchild = read_pid(&pidfile);
        assert!(child.wait().unwrap().success());
        (guard, grandchild, pgid, text)
    }

    #[test]
    fn startup_sweep_kills_a_group_whose_leader_died_if_members_match() {
        let dir = tempfile::tempdir().unwrap();
        let (guard, grandchild, pgid, text) = orphaned_group(dir.path());
        assert!(process_alive(grandchild));

        // Negativa: la marca dice que el líder era de otra carpeta; `sleep` no lo es.
        let root = tempfile::tempdir().unwrap();
        let fake = root.path().join(marker(999_999, pgid));
        let (start, _) = text.split_once('\n').unwrap();
        std::fs::write(&fake, format!("{start}\n/seraphin-no-such-dir/sh\n")).unwrap();
        sweep_orphan_process_groups(root.path(), &|_| false);
        assert!(
            process_alive(grandchild),
            "mató un grupo que no podía comprobar"
        );
        assert!(!fake.exists());

        // La marca verdadera: el líder murió, el miembro es de su carpeta y arrancó después.
        let real = root.path().join(marker(999_999, pgid));
        std::fs::write(&real, &text).unwrap();
        sweep_orphan_process_groups(root.path(), &|_| false);
        assert!(
            gone_within(grandchild, Duration::from_secs(5)),
            "el nieto huérfano sigue vivo"
        );
        drop(guard);
    }
}
