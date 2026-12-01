//! Guarda de árbol en Unix: el hijo arranca en su propio grupo de procesos
//! ([`TreeGuard::configure`]) y matar es `killpg(SIGKILL)` al grupo entero. En macOS el tope de
//! memoria lo aplica un hilo vigilante que suma la huella física (`ri_phys_footprint`) de los
//! procesos del grupo; no es un tope duro del núcleo (XNU no aplica `RLIMIT_AS`).
//!
//! Sin equivalente a `KILL_ON_JOB_CLOSE`: en macOS cada grupo activo deja una marca en la
//! carpeta temporal del sistema y [`sweep_orphan_process_groups`] mata al arrancar los grupos
//! de una ejecución que se cayó, solo si comprueba que siguen siendo los nuestros.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Cuánto se espera a que desaparezca el grupo tras matarlo.
const REAP_WAIT: Duration = Duration::from_secs(5);

/// Cada cuánto mide el vigilante la memoria del grupo.
#[cfg(target_os = "macos")]
const WATCH_INTERVAL: Duration = Duration::from_millis(50);

/// Prefijo de las marcas de grupo: `sp-pgroup-{pid de la app}-{pgid}`.
const MARKER_PREFIX: &str = "sp-pgroup-";

/// Grupo de procesos del hijo, con vigilante de memoria opcional (solo macOS).
pub struct TreeGuard {
    /// `None` si el hijo no encabeza su propio grupo (no se llamó a `configure`).
    pgid: Option<libc::pid_t>,
    /// El límite pedido no se puede aplicar en este sistema.
    limit_unenforced: bool,
    /// El vigilante mató el grupo por pasarse del tope.
    exceeded: Arc<AtomicBool>,
    /// El grupo ya se vio vacío: no se vuelve a señalar (su número podría reutilizarse).
    done: AtomicBool,
    watcher: Option<(Sender<()>, JoinHandle<()>)>,
    marker: Option<PathBuf>,
}

impl TreeGuard {
    /// Prepara `cmd` para que el hijo arranque como líder de un grupo de procesos nuevo. Sin
    /// esto la guarda queda inactiva.
    pub fn configure(cmd: &mut Command) {
        cmd.process_group(0);
    }

    /// Vigila el grupo de `child` (que debe haberse lanzado tras [`TreeGuard::configure`]).
    #[must_use]
    pub fn attach(child: &Child) -> Self {
        Self::create(child, None)
    }

    /// Como `attach`, y además mata el grupo si la memoria física del conjunto pasa de
    /// `max_process_bytes` (vigilancia periódica, solo en macOS; en otros Unix la guarda queda
    /// inactiva). Comprobar `is_active()`.
    #[must_use]
    pub fn attach_limited(child: &Child, max_process_bytes: usize) -> Self {
        Self::create(child, Some(max_process_bytes))
    }

    fn create(child: &Child, max_bytes: Option<usize>) -> Self {
        let mut guard = Self {
            pgid: None,
            limit_unenforced: false,
            exceeded: Arc::new(AtomicBool::new(false)),
            done: AtomicBool::new(false),
            watcher: None,
            marker: None,
        };
        let Ok(pid) = libc::pid_t::try_from(child.id()) else {
            return guard;
        };
        // SAFETY: `getpgid` solo lee el grupo de un pid; no toca memoria nuestra.
        let pgid = unsafe { libc::getpgid(pid) };
        // ESRCH: el hijo ya salió (es un zombi que nadie ha recogido: quien llama aún tiene su
        // `Child`), así que su pid no se ha reutilizado y ningún otro grupo puede tener ese
        // número. No es un fallo de la guarda: se sigue como si encabezara su grupo (señalarlo
        // como grupo da, como mucho, ESRCH). Si la orden no pasó por `configure` y el hijo ya
        // salió, la guarda no lo detecta: el hijo comparte nuestro grupo y lo que deje vivo no se
        // mata (riesgo aceptado; todos los motores llaman a `configure`).
        let exited =
            pgid == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if pgid != pid && !exited {
            return guard;
        }
        guard.pgid = Some(pid);
        guard.marker = mac::write_marker(pid);
        if let Some(max) = max_bytes {
            match mac::spawn_watcher(pid, max, Arc::clone(&guard.exceeded)) {
                Some(w) => guard.watcher = Some(w),
                None => guard.limit_unenforced = true,
            }
        }
        guard
    }

    /// `true` si el hijo encabeza su grupo y, si se pidió límite, el vigilante funciona.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.pgid.is_some() && !self.limit_unenforced
    }

    /// `true` si el vigilante mató el grupo por pasarse del tope de memoria.
    #[must_use]
    pub fn memory_exceeded(&self) -> bool {
        self.exceeded.load(Ordering::Acquire)
    }

    /// Mata el grupo y recoge el proceso directo.
    ///
    /// Se señala antes de recoger al líder: mientras sea un zombi su pid (y por tanto el número
    /// del grupo) no se reutiliza. Esa invariante no siempre se cumple: si quien llama ya lo
    /// recogió (`try_wait`, `JobCtx::wait_child`) y el grupo quedó vacío, el número podría
    /// reutilizarse antes de `killpg`. Riesgo residual: macOS asigna los pids en orden creciente
    /// (hasta 99 999 antes de volver a empezar), así que reutilizarlo en milisegundos es
    /// prácticamente imposible. Lo mismo vale para `reap` y `Drop`.
    pub fn kill_tree(&self, child: &mut Child) {
        self.signal();
        let _ = child.kill();
        let _ = child.wait();
        self.wait_empty();
    }

    /// Tras una salida normal: mata lo que quede vivo del grupo.
    pub fn reap(&self) {
        self.signal();
        self.wait_empty();
    }

    fn signal(&self) {
        if let Some(pgid) = self.pgid
            && !self.done.load(Ordering::Acquire)
        {
            // SAFETY: señal a un grupo que creamos; sin punteros. Un grupo ya vacío da ESRCH.
            unsafe {
                libc::killpg(pgid, libc::SIGKILL);
            }
        }
    }

    /// Espera (acotado) a que el grupo no tenga procesos.
    fn wait_empty(&self) {
        let Some(pgid) = self.pgid else { return };
        let start = Instant::now();
        while start.elapsed() < REAP_WAIT {
            if !group_exists(pgid) {
                self.done.store(true, Ordering::Release);
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for TreeGuard {
    fn drop(&mut self) {
        // Como `KILL_ON_JOB_CLOSE`: lo que quede del grupo muere con la guarda.
        self.signal();
        if let Some((stop, handle)) = self.watcher.take() {
            drop(stop);
            let _ = handle.join();
        }
        if let Some(marker) = self.marker.take() {
            let _ = std::fs::remove_file(marker);
        }
    }
}

/// ¿Queda algún proceso (vivo o zombi) en el grupo `pgid`?
fn group_exists(pgid: libc::pid_t) -> bool {
    // SAFETY: la señal 0 solo comprueba existencia y permisos.
    let r = unsafe { libc::killpg(pgid, 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// `kill(pid, 0)`: ESRCH = no existe; EPERM = existe pero es de otro usuario. Ante la duda,
/// `true` (se usa para decidir qué temporales se pueden borrar).
#[must_use]
pub fn process_alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        // Ningún proceso tiene un pid fuera de `pid_t`.
        return false;
    };
    if pid <= 0 {
        // `kill(0, …)` y negativos hablan de grupos, no de un proceso.
        return true;
    }
    // SAFETY: la señal 0 no se entrega; solo comprueba existencia.
    let r = unsafe { libc::kill(pid, 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// Mata los grupos de procesos que dejó en `root` una ejecución que ya no vive (la app se cayó
/// a mitad de una tarea) y borra sus marcas. Solo mata si comprueba que el grupo sigue siendo
/// el nuestro (en macOS: hora de arranque y ejecutable del líder, o, si el líder ya murió, que
/// todos los miembros sean ejecutables de la misma carpeta). Fuera de macOS no hay forma
/// segura de comprobarlo: no mata nada y solo borra marcas. Al mejor esfuerzo.
///
/// Las guardas escriben sus marcas en `std::env::temp_dir()`: `root` debe ser esa carpeta (la
/// app la pasa en `sweep_leftovers`; las pruebas usan otra para sus marcas copiadas).
pub fn sweep_orphan_process_groups(root: &Path, is_alive: &dyn Fn(u32) -> bool) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let own = std::process::id();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((owner, pgid)) = name.to_str().and_then(parse_marker_name) else {
            continue;
        };
        if owner == own || is_alive(owner) {
            continue;
        }
        let path = entry.path();
        // Solo archivos normales: un enlace no se sigue.
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            mac::kill_if_ours(pgid, &text);
        }
        let _ = std::fs::remove_file(&path);
    }
}

/// `(pid de la app, pgid)` de un nombre `sp-pgroup-{pid}-{pgid}`.
fn parse_marker_name(name: &str) -> Option<(u32, libc::pid_t)> {
    let rest = name.strip_prefix(MARKER_PREFIX)?;
    let (owner, pgid) = rest.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(owner) || !digits(pgid) {
        return None;
    }
    let pgid: libc::pid_t = pgid.parse().ok()?;
    (pgid > 1).then_some(())?;
    Some((owner.parse().ok()?, pgid))
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{MARKER_PREFIX, WATCH_INTERVAL};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError, Sender};
    use std::thread::JoinHandle;

    /// Hasta cuántos procesos por grupo se miden (LibreOffice, el más poblado, usa 2–3).
    const MAX_MEMBERS: usize = 256;

    /// `PROC_PIDPATHINFO_MAXSIZE` de `libproc.h`.
    const PATH_MAX_SIZE: usize = 4 * 1024;

    enum Usage {
        Ok(libc::rusage_info_v2),
        Gone,
        Failed,
    }

    fn rusage(pid: libc::pid_t) -> Usage {
        // SAFETY: `rusage_info_v2` es una estructura de enteros: el patrón de ceros es válido.
        let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        // SAFETY: con `RUSAGE_INFO_V2` el núcleo escribe como mucho un `rusage_info_v2` en el
        // búfer, que es nuestro y vive durante la llamada.
        let r = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, (&raw mut info).cast()) };
        if r == 0 {
            Usage::Ok(info)
        } else if std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
            Usage::Gone
        } else {
            Usage::Failed
        }
    }

    /// Pids del grupo (`None` si libproc falla; vacío si el grupo no tiene procesos listables).
    ///
    /// `proc_listpgrppids` (vía `proc_listpids`) devuelve 0, no -1, cuando falla: se pone errno
    /// a 0 antes y un resultado ≤ 0 con errno distinto de 0 es un fallo. Aun así, una lista vacía
    /// no prueba nada: quien la usa comprueba si el grupo sigue existiendo.
    fn members(pgid: libc::pid_t) -> Option<Vec<libc::pid_t>> {
        let mut pids = [0 as libc::pid_t; MAX_MEMBERS];
        let bytes = libc::c_int::try_from(size_of_val(&pids)).ok()?;
        // SAFETY: `__error` devuelve el puntero al errno de este hilo, válido mientras viva.
        unsafe {
            *libc::__error() = 0;
        }
        // SAFETY: el búfer es nuestro y tiene `bytes` bytes; libproc no escribe más.
        let r = unsafe { libc::proc_listpgrppids(pgid, pids.as_mut_ptr().cast(), bytes) };
        let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if r < 0 || (r == 0 && errno != 0) {
            return None;
        }
        // Se ignora el valor devuelto (bytes o recuento según la versión): el búfer iba a
        // ceros y ningún proceso tiene el pid 0.
        Some(pids.into_iter().filter(|&p| p > 0).collect())
    }

    fn exe_path(pid: libc::pid_t) -> Option<PathBuf> {
        use std::os::unix::ffi::OsStrExt;
        let mut buf = vec![0u8; PATH_MAX_SIZE];
        let size = u32::try_from(buf.len()).ok()?;
        // SAFETY: el búfer es nuestro y tiene `size` bytes.
        let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), size) };
        let n = usize::try_from(n)
            .ok()
            .filter(|&n| n > 0 && n <= buf.len())?;
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..n])))
    }

    /// Marca `sp-pgroup-{app}-{pgid}` con la hora de arranque y el ejecutable del líder, en
    /// `std::env::temp_dir()`: la misma carpeta que la app pasa a
    /// [`super::sweep_orphan_process_groups`] al arrancar (`sweep_leftovers`).
    pub(super) fn write_marker(pgid: libc::pid_t) -> Option<PathBuf> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let Usage::Ok(info) = rusage(pgid) else {
            return None;
        };
        let exe = exe_path(pgid)?;
        let path =
            std::env::temp_dir().join(format!("{MARKER_PREFIX}{}-{pgid}", std::process::id()));
        let text = format!("{}\n{}\n", info.ri_proc_start_abstime, exe.display());
        // Nunca se reutiliza ni se sigue un enlace que otro haya dejado con ese nombre.
        let create = || {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&path)
        };
        let mut file = match create() {
            Ok(file) => file,
            // Una marca vieja con el mismo nombre (pid de la app y pgid reutilizados tras un
            // cierre brusco): se borra solo si es un archivo normal y se reintenta una vez.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let stale = std::fs::symlink_metadata(&path).ok()?;
                if !stale.file_type().is_file() {
                    return None;
                }
                std::fs::remove_file(&path).ok()?;
                create().ok()?
            }
            Err(_) => return None,
        };
        if file.write_all(text.as_bytes()).is_err() {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return None;
        }
        Some(path)
    }

    /// Mata el grupo `pgid` si la marca `text` demuestra que es el que lanzamos.
    pub(super) fn kill_if_ours(pgid: libc::pid_t, text: &str) {
        let mut lines = text.lines();
        let (Some(start), Some(exe)) = (lines.next(), lines.next()) else {
            return;
        };
        let Ok(start) = start.parse::<u64>() else {
            return;
        };
        let exe = Path::new(exe);
        let ours = match rusage(pgid) {
            // El líder sigue: mismo arranque, mismo ejecutable y sigue encabezando el grupo.
            // SAFETY (getpgid): solo lee el grupo de un pid.
            Usage::Ok(info) => {
                info.ri_proc_start_abstime == start
                    && exe_path(pgid).as_deref() == Some(exe)
                    && unsafe { libc::getpgid(pgid) } == pgid
            }
            // El líder murió pero el grupo puede tener miembros: mientras exista, su número no
            // se reutiliza. Solo si todos son ejecutables de la carpeta del líder y arrancaron
            // después que él.
            Usage::Gone => {
                let Some(dir) = exe.parent() else { return };
                match members(pgid) {
                    Some(m) if !m.is_empty() => m.iter().all(|&pid| {
                        matches!(rusage(pid), Usage::Ok(i) if i.ri_proc_start_abstime >= start)
                            && exe_path(pid).is_some_and(|p| p.starts_with(dir))
                    }),
                    _ => false,
                }
            }
            Usage::Failed => false,
        };
        if ours {
            // SAFETY: señal a un grupo comprobado como nuestro; sin punteros.
            unsafe {
                libc::killpg(pgid, libc::SIGKILL);
            }
        }
    }

    /// Memoria de un proceso para el vigilante.
    #[derive(Clone, Copy)]
    enum Measure {
        Bytes(u64),
        Gone,
        Failed,
    }

    fn footprint(pid: libc::pid_t) -> Measure {
        match rusage(pid) {
            Usage::Ok(info) => Measure::Bytes(info.ri_phys_footprint),
            Usage::Gone => Measure::Gone,
            Usage::Failed => Measure::Failed,
        }
    }

    /// Qué hace el vigilante tras una medida.
    #[derive(Debug, PartialEq, Eq)]
    enum Step {
        /// Sigue vigilando.
        Continue,
        /// El grupo ya no existe: termina.
        Stop,
        /// No se pudo medir: mata el grupo (falla cerrado).
        Kill,
        /// Se pasó del tope: mata el grupo y lo anota.
        KillExceeded,
    }

    /// Una vuelta del vigilante, con el listado, la existencia del grupo y la medida inyectados
    /// (para probar los fallos de libproc).
    fn watch_step(
        pgid: libc::pid_t,
        max: u64,
        list: &dyn Fn(libc::pid_t) -> Option<Vec<libc::pid_t>>,
        exists: &dyn Fn(libc::pid_t) -> bool,
        measure: &dyn Fn(libc::pid_t) -> Measure,
    ) -> Step {
        let Some(pids) = list(pgid) else {
            return Step::Kill;
        };
        if pids.is_empty() {
            // Sin miembros listados pero con el grupo vivo: libproc falló sin decirlo. Con el
            // líder ya muerto (zombi sin recoger) el grupo también «existe»; matarlo entonces no
            // tiene efecto, así que se trata igual. Que sea seguro depende de que el líder zombi
            // retiene su pid (y con él el número del grupo) hasta que se le recoge: por eso
            // `exists` se consulta aquí y no se reordena frente a `kill`.
            return if exists(pgid) { Step::Kill } else { Step::Stop };
        }
        let mut total: u64 = 0;
        for pid in pids {
            match measure(pid) {
                Measure::Bytes(b) => total = total.saturating_add(b),
                Measure::Gone => {}
                Measure::Failed => return Step::Kill,
            }
        }
        if total > max {
            Step::KillExceeded
        } else {
            Step::Continue
        }
    }

    /// Lanza el vigilante. `None` si libproc no puede medir al líder (el límite no se aplicaría).
    pub(super) fn spawn_watcher(
        pgid: libc::pid_t,
        max_bytes: usize,
        exceeded: Arc<AtomicBool>,
    ) -> Option<(Sender<()>, JoinHandle<()>)> {
        match rusage(pgid) {
            Usage::Ok(_) | Usage::Gone => {}
            Usage::Failed => return None,
        }
        let max = u64::try_from(max_bytes).unwrap_or(u64::MAX);
        let (stop, rx) = mpsc::channel::<()>();
        let handle = std::thread::Builder::new()
            .name("sp-mem-watch".into())
            .spawn(move || {
                loop {
                    match rx.recv_timeout(WATCH_INTERVAL) {
                        Err(RecvTimeoutError::Timeout) => {}
                        _ => return,
                    }
                    match watch_step(pgid, max, &members, &super::group_exists, &footprint) {
                        Step::Continue => {}
                        Step::Stop => return,
                        Step::Kill => {
                            kill(pgid);
                            return;
                        }
                        Step::KillExceeded => {
                            exceeded.store(true, Ordering::Release);
                            kill(pgid);
                            return;
                        }
                    }
                }
            })
            .ok()?;
        Some((stop, handle))
    }

    /// Solo tras ver el grupo vivo en esta vuelta: su número no puede estar reutilizado.
    fn kill(pgid: libc::pid_t) {
        // SAFETY: señal a nuestro grupo; sin punteros.
        unsafe {
            libc::killpg(pgid, libc::SIGKILL);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{Measure, Step, watch_step};

        const MB: u64 = 1024 * 1024;

        fn step(
            list: Option<Vec<libc::pid_t>>,
            exists: bool,
            measure: &dyn Fn(libc::pid_t) -> Measure,
        ) -> Step {
            watch_step(7, 100 * MB, &|_| list.clone(), &|_| exists, measure)
        }

        #[test]
        fn a_failed_listing_kills_the_group() {
            assert_eq!(step(None, true, &|_| Measure::Bytes(0)), Step::Kill);
        }

        #[test]
        fn an_empty_listing_of_a_live_group_is_a_failure() {
            assert_eq!(step(Some(vec![]), true, &|_| Measure::Bytes(0)), Step::Kill);
            assert_eq!(
                step(Some(vec![]), false, &|_| Measure::Bytes(0)),
                Step::Stop
            );
        }

        #[test]
        fn a_failed_measure_kills_and_gone_members_do_not_count() {
            assert_eq!(
                step(Some(vec![7, 8]), true, &|_| Measure::Failed),
                Step::Kill
            );
            let gone_or_small = |pid| {
                if pid == 8 {
                    Measure::Gone
                } else {
                    Measure::Bytes(MB)
                }
            };
            assert_eq!(step(Some(vec![7, 8]), true, &gone_or_small), Step::Continue);
        }

        #[test]
        fn the_group_total_decides() {
            let each = |_| Measure::Bytes(60 * MB);
            assert_eq!(step(Some(vec![7]), true, &each), Step::Continue);
            assert_eq!(step(Some(vec![7, 8]), true, &each), Step::KillExceeded);
        }

        /// Una marca vieja con el mismo nombre se sustituye; un enlace con ese nombre, no.
        #[test]
        #[allow(clippy::unwrap_used)]
        fn a_stale_marker_is_replaced_but_a_link_is_not_followed() {
            use std::os::unix::process::CommandExt;
            let mut child = std::process::Command::new("sleep")
                .arg("30")
                .process_group(0)
                .spawn()
                .unwrap();
            let pgid = libc::pid_t::try_from(child.id()).unwrap();
            let path = std::env::temp_dir().join(format!(
                "{}{}-{pgid}",
                super::MARKER_PREFIX,
                std::process::id()
            ));

            std::fs::write(&path, "vieja\n").unwrap();
            let written = super::write_marker(pgid);
            assert_eq!(written.as_deref(), Some(path.as_path()));
            let text = std::fs::read_to_string(&path).unwrap();
            assert_ne!(text, "vieja\n");
            assert_eq!(text.lines().count(), 2, "{text}");
            std::fs::remove_file(&path).unwrap();

            let target = std::env::temp_dir().join(format!("sp-marker-target-{pgid}"));
            std::fs::write(&target, "intacto").unwrap();
            std::os::unix::fs::symlink(&target, &path).unwrap();
            assert_eq!(super::write_marker(pgid), None);
            assert!(
                std::fs::symlink_metadata(&path)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(std::fs::read_to_string(&target).unwrap(), "intacto");
            std::fs::remove_file(&path).unwrap();
            std::fs::remove_file(&target).unwrap();

            child.kill().unwrap();
            child.wait().unwrap();
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod mac {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::Sender;
    use std::thread::JoinHandle;

    pub(super) fn write_marker(_pgid: libc::pid_t) -> Option<PathBuf> {
        None
    }

    pub(super) fn kill_if_ours(_pgid: libc::pid_t, _text: &str) {}

    pub(super) fn spawn_watcher(
        _pgid: libc::pid_t,
        _max_bytes: usize,
        _exceeded: Arc<AtomicBool>,
    ) -> Option<(Sender<()>, JoinHandle<()>)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::parse_marker_name;

    #[test]
    fn marker_names_are_parsed_strictly() {
        assert_eq!(parse_marker_name("sp-pgroup-12-34"), Some((12, 34)));
        for bad in [
            "sp-pgroup-12",
            "sp-pgroup--34",
            "sp-pgroup-12-",
            "sp-pgroup-12-34-5",
            "sp-pgroup-a-34",
            "sp-pgroup-12-1",
            "sp-pgroup-12-0",
            "sp-ocr-12-34",
        ] {
            assert_eq!(parse_marker_name(bad), None, "{bad}");
        }
    }
}
