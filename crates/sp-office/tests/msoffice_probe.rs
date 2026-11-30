// Microsoft Office (COM, OSPP) solo existe en Windows.
#![cfg(windows)]
#![allow(clippy::unwrap_used)]

//! Sondeo de Microsoft Office: memoria, candados y carreras. Nunca arranca Office: la
//! conversión de prueba se sustituye por un `probe_runner` falso.

use sp_convert::{Availability, EngineMode, Format, Registry};
use sp_core::{CancelToken, ErrorCode, JobCtx, SpError};
use sp_office::{
    LibreOfficeEngine, LicenseProbe, MsOfficeEngine, OfficeLicense, run_script_for_test,
};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn fake_root(dir: &Path) -> PathBuf {
    let root = dir.join("Office16");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("WINWORD.EXE"), b"x").unwrap();
    root
}

/// Licencia que devuelve una secuencia de valores; la primera llamada puede tardar.
struct Seq {
    values: Vec<OfficeLicense>,
    first_delay: Duration,
    n: AtomicUsize,
}

impl Seq {
    fn new(values: Vec<OfficeLicense>, first_delay: Duration) -> Arc<Self> {
        Arc::new(Self {
            values,
            first_delay,
            n: AtomicUsize::new(0),
        })
    }
    fn calls(&self) -> usize {
        self.n.load(Ordering::SeqCst)
    }
}

impl LicenseProbe for Seq {
    fn license(&self) -> OfficeLicense {
        let i = self.n.fetch_add(1, Ordering::SeqCst);
        if i == 0 {
            std::thread::sleep(self.first_delay);
        }
        self.values[i.min(self.values.len() - 1)]
    }
}

fn failing_runner() -> Arc<dyn Fn() -> sp_core::SpResult<()> + Send + Sync> {
    Arc::new(|| Err(SpError::with_detail(ErrorCode::EngineFailed, "falso")))
}

fn config(dir: &Path) -> PathBuf {
    dir.join("config")
}

fn cache_file(dir: &Path) -> PathBuf {
    config(dir).join("office-probe.json")
}

#[test]
fn probe_waits_for_a_running_conversion() {
    let dir = tempfile::tempdir().unwrap();
    let ran = Arc::new(AtomicUsize::new(0));
    let r2 = Arc::clone(&ran);
    let e = Arc::new(
        MsOfficeEngine::new(
            Some(fake_root(dir.path())),
            None,
            Seq::new(vec![OfficeLicense::Active], Duration::ZERO),
        )
        .with_probe_runner(Arc::new(move || {
            r2.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })),
    );
    let held = e.hold_run_lock_for_test();
    let e2 = Arc::clone(&e);
    let t = std::thread::spawn(move || {
        use sp_convert::ConversionEngine;
        e2.probe()
    });
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(ran.load(Ordering::SeqCst), 0, "la prueba espera al candado");
    assert!(!t.is_finished());
    drop(held);
    assert_eq!(t.join().unwrap(), Availability::Ready);
    assert_eq!(ran.load(Ordering::SeqCst), 1);
}

#[test]
fn forced_probe_wins_over_a_slow_startup_probe() {
    use sp_convert::ConversionEngine;
    let dir = tempfile::tempdir().unwrap();
    // 1.ª comprobación (arranque, lenta): Inactive -> Unlicensed (se guardaría en disco).
    // 2.ª (forzada): Active, pero la conversión de prueba falla -> Failed (no se guarda).
    let lic = Seq::new(
        vec![OfficeLicense::Inactive, OfficeLicense::Active],
        Duration::from_millis(1500),
    );
    let e = Arc::new(
        MsOfficeEngine::new(
            Some(fake_root(dir.path())),
            Some(config(dir.path())),
            lic as Arc<dyn LicenseProbe>,
        )
        .with_probe_runner(failing_runner()),
    );
    let startup = {
        let e = Arc::clone(&e);
        std::thread::spawn(move || e.probe())
    };
    std::thread::sleep(Duration::from_millis(300));
    let forced = e.probe_forced();
    assert_eq!(startup.join().unwrap(), Availability::Unlicensed);
    assert!(matches!(forced, Availability::Failed(_)));
    // El resultado vigente es el forzado: ni memoria ni disco conservan el del arranque.
    assert!(matches!(e.probe(), Availability::Failed(_)));
    assert!(!cache_file(dir.path()).exists());
}

#[test]
fn invalidation_during_a_probe_discards_its_result() {
    use sp_convert::ConversionEngine;
    let dir = tempfile::tempdir().unwrap();
    let lic = Seq::new(vec![OfficeLicense::Inactive], Duration::from_millis(1200));
    let e = Arc::new(MsOfficeEngine::new(
        Some(fake_root(dir.path())),
        Some(config(dir.path())),
        Arc::clone(&lic) as Arc<dyn LicenseProbe>,
    ));
    let t = {
        let e = Arc::clone(&e);
        std::thread::spawn(move || e.probe())
    };
    std::thread::sleep(Duration::from_millis(300));
    e.invalidate_cache();
    assert_eq!(t.join().unwrap(), Availability::Unlicensed);
    assert!(!cache_file(dir.path()).exists());
    // La siguiente lectura vuelve a comprobar (nada quedó en memoria).
    assert_eq!(e.probe(), Availability::Unlicensed);
    assert_eq!(lic.calls(), 2);
}

#[test]
fn capabilities_over_all_pairs_check_the_license_once() {
    // Sin carpeta de caché y con licencia «Unknown»: antes cada par repetía OSPP.
    let dir = tempfile::tempdir().unwrap();
    let lic = Seq::new(vec![OfficeLicense::Unknown], Duration::ZERO);
    let e = MsOfficeEngine::new(
        Some(fake_root(dir.path())),
        None,
        Arc::clone(&lic) as Arc<dyn LicenseProbe>,
    );
    let stub = dir.path().join("soffice.com");
    std::fs::write(&stub, b"x").unwrap();
    let mut reg = Registry::new();
    reg.register(Arc::new(LibreOfficeEngine::new(Some(stub))));
    reg.register(Arc::new(e));
    let _ = reg.capabilities();
    let _ = reg.select(Format::Xlsx, Format::Pdf, EngineMode::Auto);
    assert_eq!(lic.calls(), 1);
}

#[test]
fn failed_probe_is_memoized_but_not_persisted() {
    use sp_convert::ConversionEngine;
    let dir = tempfile::tempdir().unwrap();
    let lic = Seq::new(vec![OfficeLicense::Active], Duration::ZERO);
    let e = MsOfficeEngine::new(
        Some(fake_root(dir.path())),
        Some(config(dir.path())),
        Arc::clone(&lic) as Arc<dyn LicenseProbe>,
    )
    .with_probe_runner(failing_runner());
    assert!(matches!(e.probe(), Availability::Failed(_)));
    assert!(matches!(e.probe(), Availability::Failed(_)));
    assert_eq!(lic.calls(), 1);
    assert!(!cache_file(dir.path()).exists());
}

fn spawn_sleeper() -> Child {
    Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 120"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn alive(pid: u32) -> bool {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
}

#[test]
fn abort_before_declaring_a_pid_sweeps_new_automation_instances_only() {
    // El señuelo lanza dos procesos fuera del Job y NO declara su PID (Office colgado al
    // arrancar): uno «de automatización» (`-Embedding` en su línea de órdenes, como los que
    // arranca COM) y otro sin marca, como un Word que el usuario abre en ese intervalo.
    let dir = tempfile::tempdir().unwrap();
    let user_pid = dir.path().join("usuario.pid");
    let silent = format!(
        r#"
$a = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{{ CommandLine = 'powershell.exe -NoProfile -Command "Start-Sleep -Seconds 120 # /Automation -Embedding"' }}
$b = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{{ CommandLine = 'powershell.exe -NoProfile -Command "Start-Sleep -Seconds 120"' }}
Set-Content -Path '{}' -Value $b.ProcessId
Start-Sleep -Seconds 120
"#,
        user_pid.display()
    );
    let script = dir.path().join("silent.ps1");
    std::fs::write(&script, silent).unwrap();
    let mut bystander = spawn_sleeper();
    let ctx = JobCtx::for_test(CancelToken::new());
    let (result, declared, killed) =
        run_script_for_test(&script, &ctx, Duration::from_secs(10), "POWERSHELL.EXE");
    let user: u32 = std::fs::read_to_string(&user_pid)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let user_alive = alive(user);
    let _ = Command::new("taskkill")
        .args(["/F", "/PID", &user.to_string()])
        .output();
    assert_eq!(result.unwrap_err().code, ErrorCode::Timeout);
    assert!(declared.is_none());
    assert!(
        killed,
        "se barrió la instancia de automatización creada por la tarea"
    );
    assert!(
        user_alive,
        "una instancia nueva sin /Automation ni -Embedding no se toca"
    );
    assert!(
        bystander.try_wait().unwrap().is_none(),
        "la instancia previa sigue viva"
    );
    let _ = bystander.kill();
    let _ = bystander.wait();
}

#[test]
fn registry_refresh_calls_are_serialized() {
    // Dos recargas simultáneas no se pisan: la segunda espera a la primera.
    let dir = tempfile::tempdir().unwrap();
    let lic = Seq::new(vec![OfficeLicense::Inactive], Duration::from_millis(800));
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut reg = Registry::new();
    reg.register(Arc::new(MsOfficeEngine::new(
        Some(fake_root(dir.path())),
        None,
        lic as Arc<dyn LicenseProbe>,
    )));
    let reg = Arc::new(reg);
    let handles: Vec<_> = (0..2)
        .map(|i| {
            let (reg, order) = (Arc::clone(&reg), Arc::clone(&order));
            std::thread::spawn(move || {
                reg.refresh();
                order.lock().unwrap().push(i);
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(order.lock().unwrap().len(), 2);
}

/// Motor de «otra sesión» con la misma carpeta de configuración y una conversión de prueba que
/// cuenta sus llamadas.
fn session(dir: &Path, lic: Arc<Seq>, runs: &Arc<AtomicUsize>) -> MsOfficeEngine {
    let r = Arc::clone(runs);
    MsOfficeEngine::new(
        Some(fake_root(dir)),
        Some(config(dir)),
        lic as Arc<dyn LicenseProbe>,
    )
    .with_probe_runner(Arc::new(move || {
        r.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }))
}

#[test]
fn a_cached_ready_rechecks_only_the_license_and_drops_to_unlicensed() {
    use sp_convert::ConversionEngine;
    let dir = tempfile::tempdir().unwrap();
    let runs = Arc::new(AtomicUsize::new(0));
    // Sesión 1: licencia activa y prueba correcta -> Ready guardado en disco.
    let first = session(
        dir.path(),
        Seq::new(vec![OfficeLicense::Active], Duration::ZERO),
        &runs,
    );
    assert_eq!(first.probe(), Availability::Ready);
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    // Sesión 2: la caché dice Ready, pero la licencia ya no está activa.
    let lic = Seq::new(vec![OfficeLicense::Inactive], Duration::ZERO);
    let second = session(dir.path(), Arc::clone(&lic), &runs);
    assert_eq!(
        second.probe(),
        Availability::Ready,
        "primero se fía de la caché"
    );
    assert_eq!(lic.calls(), 0);
    assert!(
        second.recheck_license(),
        "la licencia caducada cambia el estado"
    );
    assert_eq!(lic.calls(), 1);
    assert_eq!(second.probe(), Availability::Unlicensed);
    assert_eq!(runs.load(Ordering::SeqCst), 1, "sin conversión de prueba");
    let saved = std::fs::read_to_string(cache_file(dir.path())).unwrap();
    assert!(saved.contains("\"unlicensed\""), "{saved}");

    // Sesión 3: arranca ya como Unlicensed y no vuelve a comprobar nada.
    let lic3 = Seq::new(vec![OfficeLicense::Active], Duration::ZERO);
    let third = session(dir.path(), Arc::clone(&lic3), &runs);
    assert_eq!(third.probe(), Availability::Unlicensed);
    assert!(!third.recheck_license());
    assert_eq!(lic3.calls(), 0);
}

#[test]
fn a_cached_ready_with_an_active_license_stays_ready() {
    use sp_convert::ConversionEngine;
    let dir = tempfile::tempdir().unwrap();
    let runs = Arc::new(AtomicUsize::new(0));
    let first = session(
        dir.path(),
        Seq::new(vec![OfficeLicense::Active], Duration::ZERO),
        &runs,
    );
    assert_eq!(first.probe(), Availability::Ready);
    // Un Ready recién sondeado en esta sesión no se vuelve a comprobar.
    assert!(!first.recheck_license());

    let lic = Seq::new(vec![OfficeLicense::Active], Duration::ZERO);
    let second = session(dir.path(), Arc::clone(&lic), &runs);
    assert_eq!(second.probe(), Availability::Ready);
    assert!(!second.recheck_license());
    assert_eq!(lic.calls(), 1);
    assert_eq!(second.probe(), Availability::Ready);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}
