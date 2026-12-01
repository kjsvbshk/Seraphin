//! Guarda de árbol de procesos: Job Object de Windows con `KILL_ON_JOB_CLOSE` y, opcionalmente,
//! un tope de memoria por proceso; en Unix, grupo de procesos propio (ver `process/unix.rs`). Al
//! soltarla mueren todos los procesos del árbol.

#[cfg(windows)]
pub use win::TreeGuard;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{TreeGuard, process_alive, sweep_orphan_process_groups};

/// En Windows el Job Object (`KILL_ON_JOB_CLOSE`) no deja huérfanos: no hay nada que barrer.
#[cfg(windows)]
pub fn sweep_orphan_process_groups(_root: &std::path::Path, _is_alive: &dyn Fn(u32) -> bool) {}

#[cfg(windows)]
mod win {
    use std::os::windows::io::AsRawHandle;
    use std::process::{Child, Command};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
        TerminateJobObject,
    };

    /// Cuánto se espera a que desaparezca el árbol de procesos tras matarlo (suelta los
    /// bloqueos del perfil temporal antes de borrarlo).
    const REAP_WAIT: Duration = Duration::from_secs(5);

    /// Job Object con `KILL_ON_JOB_CLOSE`: al soltarlo (o terminarlo) mueren todos sus procesos.
    /// `None` si Windows no dejó crearlo o asignarle el proceso.
    pub struct TreeGuard(Option<HANDLE>);

    // SAFETY: el handle de un Job Object es un valor opaco del kernel que puede usarse y
    // cerrarse desde cualquier hilo.
    unsafe impl Send for TreeGuard {}
    // SAFETY: las operaciones sobre el handle (terminar, consultar) son seguras entre hilos.
    unsafe impl Sync for TreeGuard {}

    impl TreeGuard {
        /// En Windows no hace falta preparar la orden: el Job se asigna tras lanzarla.
        pub fn configure(_cmd: &mut Command) {}

        /// El tope de Windows lo aplica el núcleo (la reserva falla dentro del proceso): la
        /// guarda nunca mata por memoria.
        #[must_use]
        pub fn memory_exceeded(&self) -> bool {
            false
        }

        /// Crea el Job y le asigna `child` (los procesos que éste lance después heredan el Job).
        /// Si Windows no deja crearlo o asignarlo la guarda queda inactiva (`is_active()` es
        /// `false`) y solo se podrá matar el proceso directo.
        #[must_use]
        pub fn attach(child: &Child) -> Self {
            Self::create(child, None)
        }

        /// Como `attach`, y además limita a `max_process_bytes` la memoria que puede reservar
        /// cada proceso del Job (memoria confirmada por proceso, `ProcessMemoryLimit`).
        /// Si el Job no se pudo crear o asignar, el límite NO se aplica: comprobar `is_active()`.
        #[must_use]
        pub fn attach_limited(child: &Child, max_process_bytes: usize) -> Self {
            Self::create(child, Some(max_process_bytes))
        }

        fn create(child: &Child, max_process_bytes: Option<usize>) -> Self {
            // SAFETY: llamadas FFI con punteros válidos durante la llamada; el handle devuelto
            // se cierra en `Drop` (o aquí si falla la configuración).
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return Self(None);
                }
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if let Some(max) = max_process_bytes {
                    info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
                    info.ProcessMemoryLimit = max;
                }
                let ok = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&info).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) != 0
                    && AssignProcessToJobObject(job, child.as_raw_handle().cast()) != 0;
                if ok {
                    Self(Some(job))
                } else {
                    CloseHandle(job);
                    Self(None)
                }
            }
        }

        /// `true` si el Job existe y el proceso está dentro de él (el límite, si lo hay, rige).
        #[must_use]
        pub fn is_active(&self) -> bool {
            self.0.is_some()
        }

        /// Mata el árbol y recoge el proceso directo.
        pub fn kill_tree(&self, child: &mut Child) {
            self.terminate();
            let _ = child.kill();
            let _ = child.wait();
            self.wait_empty();
        }

        /// Tras una salida normal: mata lo que quede vivo (p. ej. un `soffice.bin` rezagado).
        pub fn reap(&self) {
            self.terminate();
            self.wait_empty();
        }

        fn terminate(&self) {
            if let Some(job) = self.0 {
                // SAFETY: `job` es un handle de Job válido hasta `Drop`.
                unsafe {
                    TerminateJobObject(job, 1);
                }
            }
        }

        /// Espera (acotado) a que el Job quede sin procesos activos.
        fn wait_empty(&self) {
            let Some(job) = self.0 else { return };
            let start = Instant::now();
            while start.elapsed() < REAP_WAIT {
                let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION {
                    TotalUserTime: 0,
                    TotalKernelTime: 0,
                    ThisPeriodTotalUserTime: 0,
                    ThisPeriodTotalKernelTime: 0,
                    TotalPageFaultCount: 0,
                    TotalProcesses: 0,
                    ActiveProcesses: 0,
                    TotalTerminatedProcesses: 0,
                };
                // SAFETY: `info` tiene el tamaño indicado y `job` es válido.
                let ok = unsafe {
                    QueryInformationJobObject(
                        job,
                        JobObjectBasicAccountingInformation,
                        std::ptr::from_mut(&mut info).cast(),
                        size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                        std::ptr::null_mut(),
                    )
                };
                if ok == 0 || info.ActiveProcesses == 0 {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    impl Drop for TreeGuard {
        fn drop(&mut self) {
            if let Some(job) = self.0.take() {
                // SAFETY: cierra el handle propio; con KILL_ON_JOB_CLOSE mata lo que quede.
                unsafe {
                    CloseHandle(job);
                }
            }
        }
    }
}

/// ¿Sigue en ejecución el proceso `pid`? Ante la duda (p. ej. sin permiso para consultarlo),
/// `true`: se usa para decidir qué temporales se pueden borrar.
#[cfg(windows)]
#[must_use]
pub fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, STILL_ACTIVE,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: abre un manejador de solo consulta, lee su código de salida en una variable propia
    // y lo cierra; no se usa después.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            // «Parámetro no válido» es la respuesta para un PID que no existe.
            return GetLastError() != ERROR_INVALID_PARAMETER;
        }
        let mut code = 0;
        let ok = GetExitCodeProcess(process, &raw mut code);
        CloseHandle(process);
        ok == 0 || code == STILL_ACTIVE as u32
    }
}
