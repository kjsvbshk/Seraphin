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
        if unsafe { libc::getpgid(pid) } != pid {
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
    pub fn kill_tree(&self, child: &mut Child) {
        // Antes de recoger al líder: mientras sea un zombi su pid (y el del grupo) no se reutiliza.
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

    /// Pids del grupo (`None` si libproc falla; vacío si el grupo ya no existe).
    fn members(pgid: libc::pid_t) -> Option<Vec<libc::pid_t>> {
        let mut pids = [0 as libc::pid_t; MAX_MEMBERS];
        let bytes = libc::c_int::try_from(size_of_val(&pids)).ok()?;
        // SAFETY: el búfer es nuestro y tiene `bytes` bytes; libproc no escribe más.
        let r = unsafe { libc::proc_listpgrppids(pgid, pids.as_mut_ptr().cast(), bytes) };
        if r < 0 {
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

    /// Marca `sp-pgroup-{app}-{pgid}` con la hora de arranque y el ejecutable del líder.
    pub(super) fn write_marker(pgid: libc::pid_t) -> Option<PathBuf> {
        let Usage::Ok(info) = rusage(pgid) else {
            return None;
        };
        let exe = exe_path(pgid)?;
        let path =
            std::env::temp_dir().join(format!("{MARKER_PREFIX}{}-{pgid}", std::process::id()));
        let text = format!("{}\n{}\n", info.ri_proc_start_abstime, exe.display());
        std::fs::write(&path, text).ok()?;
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
                    let Some(pids) = members(pgid) else {
                        // Sin poder medir no se sigue sin límite: falla cerrado.
                        kill(pgid);
                        return;
                    };
                    if pids.is_empty() {
                        return;
                    }
                    let mut total: u64 = 0;
                    for pid in pids {
                        match rusage(pid) {
                            Usage::Ok(info) => {
                                total = total.saturating_add(info.ri_phys_footprint);
                            }
                            Usage::Gone => {}
                            Usage::Failed => {
                                kill(pgid);
                                return;
                            }
                        }
                    }
                    if total > max {
                        exceeded.store(true, Ordering::Release);
                        kill(pgid);
                        return;
                    }
                }
            })
            .ok()?;
        Some((stop, handle))
    }

    /// Solo con miembros vistos en esta vuelta: el número del grupo no puede estar reutilizado.
    fn kill(pgid: libc::pid_t) {
        // SAFETY: señal a nuestro grupo; sin punteros.
        unsafe {
            libc::killpg(pgid, libc::SIGKILL);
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
