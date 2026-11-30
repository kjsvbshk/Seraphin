//! Ejecución de un proceso auxiliar (PowerShell, cscript) con la salida estándar capturada,
//! dentro de un Job Object, con cancelación y tiempo límite.
//!
//! Si el proceso informa de un PID propio con una línea `SPPID:<n>` (la instancia de Office que
//! lanzó por COM, que queda FUERA del Job porque la arranca el servicio DCOM), al cancelar o
//! vencer el tiempo se mata ese PID —y solo ese, y solo si su imagen es la esperada—, nunca un
//! Office que el usuario tuviera abierto.
//!
//! Si el proceso se aborta ANTES de declarar su PID (p. ej. Office colgado al arrancar), se
//! matan las instancias de esa imagen que no existían antes de lanzarlo, se crearon después de
//! que arrancara el Job y además son instancias de automatización (su línea de órdenes lleva
//! `/Automation` o `-Embedding`, como las que arranca COM), para no dejar Office huérfano sin
//! tocar nunca un Word/Excel que el usuario abra en ese intervalo.

use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TreeGuard};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(20);
/// Tope de salida estándar que se conserva (el resto se descarta).
const MAX_STDOUT: usize = 1 << 20;
/// Cola de stderr que se conserva para los detalles de error.
const STDERR_TAIL: usize = 2048;
const PID_PREFIX: &str = "SPPID:";

pub(crate) struct Outcome {
    /// Código de salida, o `Cancelled`/`Timeout`/`EngineUnavailable`.
    pub result: SpResult<i32>,
    pub stdout: String,
    /// Últimos ≤ 2 KB de stderr.
    pub stderr_tail: String,
    /// PID que el proceso declaró como propio (`SPPID:`), si lo hizo.
    pub declared_pid: Option<u32>,
    /// ¿Se mató algún proceso de Office (declarado o huérfano) al abortar?
    pub killed_declared: bool,
}

/// Lanza `program args…` y espera. `ctx` aporta cancelación y tiempo límite de la tarea;
/// `kill_image` es el nombre de imagen (p. ej. `WINWORD.EXE`) del proceso declarado.
pub(crate) fn run_capture(
    program: &Path,
    args: &[OsString],
    ctx: Option<&JobCtx>,
    timeout: Duration,
    kill_image: Option<&str>,
) -> Outcome {
    let fail = |e: SpError| Outcome {
        result: Err(e),
        stdout: String::new(),
        stderr_tail: String::new(),
        declared_pid: None,
        killed_declared: false,
    };
    if let Some(ctx) = ctx
        && let Err(e) = ctx.check()
    {
        return fail(e);
    }
    let deadline = Instant::now() + timeout;
    // Instancias previas de la imagen y hora de inicio, para barrer huérfanos si se aborta.
    let before: Vec<u32> = kill_image.map(sys::pids_by_image).unwrap_or_default();
    let started = sys::now_filetime();

    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return fail(SpError::with_detail(
                ErrorCode::EngineUnavailable,
                format!("{}: {e}", program.display()),
            ));
        }
    };
    let guard = TreeGuard::attach(&child);

    let pid = Arc::new(AtomicU32::new(0));
    let text = Arc::new(Mutex::new(String::new()));
    let tail = Arc::new(Mutex::new(Vec::<u8>::new()));
    let out_reader = child.stdout.take().map(|out| {
        let (pid, text) = (Arc::clone(&pid), Arc::clone(&text));
        std::thread::spawn(move || {
            let mut reader = BufReader::new(out);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                // Bytes y decodificación tolerante: la salida puede venir en la página OEM.
                match reader.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let line = String::from_utf8_lossy(&buf).into_owned();
                if let Some(n) = line
                    .trim()
                    .strip_prefix(PID_PREFIX)
                    .and_then(|v| v.parse::<u32>().ok())
                {
                    pid.store(n, Ordering::SeqCst);
                    continue;
                }
                let mut t = text.lock().unwrap_or_else(PoisonError::into_inner);
                if t.len() < MAX_STDOUT {
                    t.push_str(line.trim_end_matches(['\r', '\n']));
                    t.push('\n');
                }
            }
        })
    });
    let err_reader = child.stderr.take().map(|mut err| {
        let tail = Arc::clone(&tail);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 1024];
            while let Ok(n) = err.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                let mut t = tail.lock().unwrap_or_else(PoisonError::into_inner);
                t.extend_from_slice(&chunk[..n]);
                if t.len() > STDERR_TAIL {
                    let cut = t.len() - STDERR_TAIL;
                    t.drain(..cut);
                }
            }
        })
    });

    let waited = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status.code().unwrap_or(-1)),
            Ok(None) => {}
            Err(e) => break Err(SpError::from(e)),
        }
        if let Some(ctx) = ctx
            && let Err(e) = ctx.check()
        {
            break Err(e);
        }
        if Instant::now() >= deadline {
            break Err(SpError::new(ErrorCode::Timeout));
        }
        std::thread::sleep(POLL);
    };

    let mut killed = false;
    match &waited {
        Ok(_) => guard.reap(),
        Err(_) => {
            guard.kill_tree(&mut child);
            // El PowerShell ya no existe; la instancia de Office que lanzó sí podría seguir viva.
            if let Some(image) = kill_image {
                let declared = pid.load(Ordering::SeqCst);
                if declared != 0 {
                    killed = sys::kill_pid_if_image(declared, image);
                } else {
                    // Sin PID declarado: solo lo creado después de empezar, que no estaba antes
                    // y que arrancó COM (no una ventana abierta por el usuario).
                    for p in sys::pids_by_image(image) {
                        if !before.contains(&p)
                            && sys::created_at(p).is_some_and(|c| c >= started)
                            && sys::command_line(p).is_some_and(|c| is_automation(&c))
                            && sys::kill_pid_if_image(p, image)
                        {
                            killed = true;
                        }
                    }
                }
            }
        }
    }
    for h in [out_reader, err_reader].into_iter().flatten() {
        let _ = h.join();
    }
    let stdout = text.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let stderr_tail = String::from_utf8_lossy(&tail.lock().unwrap_or_else(PoisonError::into_inner))
        .trim()
        .to_owned();
    let declared = pid.load(Ordering::SeqCst);
    Outcome {
        result: waited,
        stdout,
        stderr_tail,
        declared_pid: (declared != 0).then_some(declared),
        killed_declared: killed,
    }
}

/// ¿Línea de órdenes de una instancia de Office arrancada por COM (`/Automation -Embedding`)?
fn is_automation(command_line: &str) -> bool {
    let c = command_line.to_ascii_lowercase();
    c.contains("/automation") || c.contains("-embedding")
}

#[cfg(windows)]
mod sys {
    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessCommandLineInformation,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, FILETIME, INVALID_HANDLE_VALUE, UNICODE_STRING,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    };

    fn ft(f: &FILETIME) -> u64 {
        (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)
    }

    pub(super) fn now_filetime() -> u64 {
        let mut f = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        // SAFETY: `f` es válido para escritura.
        unsafe { GetSystemTimeAsFileTime(&raw mut f) };
        ft(&f)
    }

    /// PIDs de los procesos cuya imagen se llama `image` (sin distinguir mayúsculas).
    pub(super) fn pids_by_image(image: &str) -> Vec<u32> {
        let mut out = Vec::new();
        // SAFETY: instantánea de procesos; la estructura se inicializa con su tamaño y el
        // handle se cierra siempre.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snap, &raw mut e) != 0;
            while ok {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&e.szExeFile[..len]);
                if name.eq_ignore_ascii_case(image) {
                    out.push(e.th32ProcessID);
                }
                ok = Process32NextW(snap, &raw mut e) != 0;
            }
            CloseHandle(snap);
        }
        out
    }

    /// Hora de creación del proceso (FILETIME).
    pub(super) fn created_at(pid: u32) -> Option<u64> {
        // SAFETY: llamadas FFI con punteros a locales válidos; el handle se cierra.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let zero = FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let (mut c, mut x, mut k, mut u) = (zero, zero, zero, zero);
            let ok = GetProcessTimes(h, &raw mut c, &raw mut x, &raw mut k, &raw mut u) != 0;
            CloseHandle(h);
            ok.then(|| ft(&c))
        }
    }

    /// Tope del bloque que devuelve `NtQueryInformationProcess` con la línea de órdenes.
    const MAX_COMMAND_LINE: u32 = 64 * 1024;

    /// Línea de órdenes de otro proceso (`None` si no se puede leer: entonces no se toca).
    pub(super) fn command_line(pid: u32) -> Option<String> {
        // SAFETY: llamadas FFI con punteros a locales válidos; el handle se cierra siempre. El
        // búfer está alineado a 8 (`u64`) para el `UNICODE_STRING` del principio, cuyo `Buffer`
        // apunta dentro del mismo búfer y se lee con la longitud (en bytes) que indica.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut len = 0u32;
            let _ = NtQueryInformationProcess(
                h,
                ProcessCommandLineInformation,
                std::ptr::null_mut(),
                0,
                &raw mut len,
            );
            let header = size_of::<UNICODE_STRING>() as u32;
            if len < header || len > MAX_COMMAND_LINE {
                CloseHandle(h);
                return None;
            }
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            let status = NtQueryInformationProcess(
                h,
                ProcessCommandLineInformation,
                buf.as_mut_ptr().cast(),
                len,
                &raw mut len,
            );
            CloseHandle(h);
            if status < 0 {
                return None;
            }
            let us = &*buf.as_ptr().cast::<UNICODE_STRING>();
            let start = buf.as_ptr().cast::<u8>();
            let end = start.add(buf.len() * 8);
            let units = usize::from(us.Length) / 2;
            let text = us.Buffer.cast_const().cast::<u8>();
            if us.Buffer.is_null() || text < start || text.add(units * 2) > end {
                return None;
            }
            Some(String::from_utf16_lossy(std::slice::from_raw_parts(
                us.Buffer, units,
            )))
        }
    }

    /// Mata `pid` solo si su imagen termina en `image` (protege de PIDs reutilizados). Espera a
    /// que desaparezca (acotado). `true` si lo terminó.
    pub(super) fn kill_pid_if_image(pid: u32, image: &str) -> bool {
        // SAFETY: llamadas FFI; el handle se cierra siempre y el búfer tiene la longitud
        // indicada.
        unsafe {
            let h = OpenProcess(
                PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            );
            if h.is_null() {
                return false;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let mut killed = false;
            if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &raw mut len) != 0 {
                let path = String::from_utf16_lossy(&buf[..len as usize]);
                let name = path.rsplit(['\\', '/']).next().unwrap_or("");
                if name.eq_ignore_ascii_case(image) && TerminateProcess(h, 1) != 0 {
                    WaitForSingleObject(h, 5000);
                    killed = true;
                }
            }
            CloseHandle(h);
            killed
        }
    }
}

#[cfg(not(windows))]
mod sys {
    pub(super) fn now_filetime() -> u64 {
        0
    }
    pub(super) fn pids_by_image(_image: &str) -> Vec<u32> {
        Vec::new()
    }
    pub(super) fn created_at(_pid: u32) -> Option<u64> {
        None
    }
    pub(super) fn kill_pid_if_image(_pid: u32, _image: &str) -> bool {
        false
    }
    pub(super) fn command_line(_pid: u32) -> Option<String> {
        None
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_com_started_instances_count_as_automation() {
        assert!(is_automation(
            r#""C:\Program Files\Microsoft Office\Root\Office16\WINWORD.EXE" /Automation -Embedding"#
        ));
        assert!(is_automation(r#""EXCEL.EXE" -Embedding"#));
        assert!(!is_automation(
            r#""C:\Program Files\Microsoft Office\Root\Office16\WINWORD.EXE" /n "C:\informe.docx""#
        ));
        assert!(!is_automation(r#""EXCEL.EXE""#));
    }

    #[cfg(windows)]
    #[test]
    fn reads_the_command_line_of_a_child_process() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping", "-n", "3", "127.0.0.1", "-Embedding-marca"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let line = sys::command_line(child.id());
        let _ = child.kill();
        let _ = child.wait();
        let line = line.unwrap();
        assert!(line.contains("-Embedding-marca"), "{line}");
        assert!(is_automation(&line));
        assert_eq!(sys::command_line(u32::MAX), None);
    }
}
