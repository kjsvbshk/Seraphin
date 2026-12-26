//! Cola de tareas: ejecuta [`JobRunner`]s con concurrencia limitada, progreso y cancelación.
//!
//! La cola es independiente de Tauri: posee su propio runtime de tokio, así que se puede crear
//! desde código síncrono (tests incluidos). Los eventos salen por un canal `broadcast`.

#[cfg(panic = "abort")]
compile_error!("sp-core JobQueue requires panic=unwind: catch_unwind contains engine panics");

use crate::cancel::CancelToken;
use crate::error::{ErrorCode, SpError, SpResult};
use crate::paths::OutputTarget;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::{Child, ExitStatus};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use tokio::sync::{Notify, Semaphore, broadcast};
use uuid::Uuid;

/// Capacidad del canal de eventos. Un suscriptor que se retrasa más de este número de eventos
/// recibe `RecvError::Lagged(n)` y se salta los `n` más antiguos; los eventos terminales
/// (`Done`/`Failed`/`Cancelled`) pueden perderse en ese caso, así que los consumidores lentos
/// deben tolerar `Lagged` y seguir leyendo.
const EVENT_CAPACITY: usize = 256;

/// Identificador de tarea; se serializa como cadena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JobId(Uuid);

impl JobId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for JobId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for JobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Qué hay que hacer: herramienta, entradas, opciones libres y destino de la salida.
#[derive(Clone, Serialize, Deserialize)]
pub struct JobSpec {
    pub tool: String,
    pub inputs: Vec<PathBuf>,
    #[serde(default)]
    pub options: serde_json::Value,
    pub output: OutputTarget,
}

/// Claves de `options` que nunca salen en `Debug`: las contraseñas y lo que el usuario escribe o
/// dibuja sobre el documento (`items`), en sus formularios (`values`), como marca de agua
/// (`content`), como anotaciones (`add`) o en una firma digital (`reason`, `location`); y la
/// contraseña del certificado (`pfx_password`).
const HIDDEN_OPTIONS: [&str; 10] = [
    "password",
    "new_password",
    "passwords",
    "items",
    "values",
    "content",
    "add",
    "pfx_password",
    "reason",
    "location",
];

/// A mano: esas claves de `options` no se imprimen (ni en logs ni en mensajes de pánico).
impl fmt::Debug for JobSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut options = self.options.clone();
        if let Some(map) = options.as_object_mut() {
            for key in HIDDEN_OPTIONS {
                if let Some(value) = map.get_mut(key) {
                    *value = serde_json::Value::String("…".into());
                }
            }
        }
        f.debug_struct("JobSpec")
            .field("tool", &self.tool)
            .field("inputs", &self.inputs)
            .field("options", &options)
            .field("output", &self.output)
            .finish()
    }
}

/// Resultado de una tarea terminada con éxito.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobOutcome {
    pub outputs: Vec<PathBuf>,
    /// Primer motor usado (compatibilidad); en tareas de varias entradas ver `engines`.
    pub engine: Option<String>,
    /// Motores usados, sin repetir y en orden de primer uso (varias entradas pueden usar
    /// motores distintos).
    #[serde(default)]
    pub engines: Vec<String>,
    /// Avisos para el usuario, en español (entradas omitidas de un ZIP, soporte parcial…).
    #[serde(default)]
    pub notices: Vec<String>,
}

type ProgressFn = dyn Fn(f32, &str) + Send + Sync;

/// Contexto que recibe el runner: cancelación, tiempo límite y reporte de progreso.
#[derive(Clone)]
pub struct JobCtx {
    pub cancel: CancelToken,
    /// Instante límite de la tarea (si la cola tiene `with_job_timeout`).
    deadline: Option<Instant>,
    /// Duración con la que se calculó `deadline` (para dar el mismo plazo a cada parte).
    timeout: Option<Duration>,
    progress: Arc<ProgressFn>,
}

impl JobCtx {
    /// Punto de control único de los runners y motores: `Err(Cancelled)` si se canceló y
    /// `Err(Timeout)` si se agotó el tiempo límite de la tarea. Llámalo entre pasos y dentro de
    /// los bucles largos; la cancelación gana sobre el tiempo límite.
    pub fn check(&self) -> SpResult<()> {
        self.cancel.check()?;
        if self.deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(SpError::new(ErrorCode::Timeout));
        }
        Ok(())
    }

    /// Tiempo que queda hasta el límite, si lo hay (`Duration::ZERO` si ya venció).
    pub fn remaining(&self) -> Option<Duration> {
        self.deadline
            .map(|d| d.saturating_duration_since(Instant::now()))
    }

    /// Tiempo límite configurado para la tarea (el que fijó la cola o `options.timeout_sec`).
    pub fn timeout(&self) -> Option<Duration> {
        self.timeout
    }

    /// Contexto hijo con la misma cancelación y el mismo progreso, pero con su propio plazo:
    /// `Some(t)` empieza a contar ahora; `None` lo quita (sigue siendo cancelable). Sirve para
    /// que cada archivo de un lote (p. ej. cada entrada de un ZIP) tenga su propio límite.
    #[must_use]
    pub fn child_with_deadline(&self, timeout: Option<Duration>) -> Self {
        Self {
            cancel: self.cancel.clone(),
            deadline: timeout.map(|t| Instant::now() + t),
            timeout,
            progress: Arc::clone(&self.progress),
        }
    }

    /// Contexto hijo para una parte del trabajo: misma cancelación y mismo plazo, y su progreso
    /// (de 0 a 1) se reporta dentro del tramo `from..to` del de este. Sirve para encadenar pasos
    /// que reportan cada uno su progreso entero.
    #[must_use]
    pub fn slice(&self, from: f32, to: f32) -> Self {
        let parent = Arc::clone(&self.progress);
        Self {
            cancel: self.cancel.clone(),
            deadline: self.deadline,
            timeout: self.timeout,
            progress: Arc::new(move |fraction, stage| {
                parent(from + fraction * (to - from), stage);
            }),
        }
    }

    /// Espera a un proceso hijo (LibreOffice, Tesseract…) sin dejarlo huérfano: sondea
    /// [`check`](Self::check) cada `poll` y, si la tarea se cancela o vence, mata el proceso, lo
    /// recoge y devuelve el error. Es el patrón obligatorio para todo motor que lance procesos:
    /// nunca `child.wait()` a secas.
    pub fn wait_child(&self, child: &mut Child, poll: Duration) -> SpResult<ExitStatus> {
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(status);
            }
            if let Err(e) = self.check() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
            std::thread::sleep(poll);
        }
    }

    /// Reporta progreso; `fraction` se limita a `[0, 1]` (NaN cuenta como 0).
    pub fn progress(&self, fraction: f32, stage: &str) {
        let f = if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        };
        (self.progress)(f, stage);
    }

    /// Contexto para trabajo corto fuera de la cola de tareas (un comando): con plazo y sin
    /// reporte de progreso.
    ///
    /// No hay cola que propague una cancelación: si quien llama no activa `cancel` por su
    /// cuenta, solo rige el plazo (`timeout`).
    #[must_use]
    pub fn standalone(cancel: CancelToken, timeout: Duration) -> Self {
        Self::for_test_with_timeout(cancel, timeout)
    }

    /// Contexto sin cola que descarta el progreso; para tests de otros crates.
    pub fn for_test(cancel: CancelToken) -> Self {
        Self {
            cancel,
            deadline: None,
            timeout: None,
            progress: Arc::new(|_, _| {}),
        }
    }

    /// Como [`for_test`](Self::for_test) con un tiempo límite que empieza a contar ya.
    pub fn for_test_with_timeout(cancel: CancelToken, timeout: Duration) -> Self {
        Self {
            deadline: Some(Instant::now() + timeout),
            timeout: Some(timeout),
            ..Self::for_test(cancel)
        }
    }
}

impl fmt::Debug for JobCtx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobCtx")
            .field("cancel", &self.cancel)
            .finish_non_exhaustive()
    }
}

/// Ejecuta una tarea de forma síncrona (la cola la llama en un hilo bloqueante).
pub trait JobRunner: Send + Sync {
    fn run(&self, spec: &JobSpec, ctx: &JobCtx) -> SpResult<JobOutcome>;
}

/// Evento del ciclo de vida de una tarea, serializado con `kind` en `snake_case`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobEvent {
    Queued {
        id: JobId,
    },
    Progress {
        id: JobId,
        fraction: f32,
        stage: String,
    },
    Done {
        id: JobId,
        outcome: JobOutcome,
    },
    Failed {
        id: JobId,
        error: SpError,
    },
    Cancelled {
        id: JobId,
    },
}

struct Entry {
    cancel: CancelToken,
    wake: Arc<Notify>,
}

/// Límites (segundos) del tiempo máximo que una tarea puede pedir con `options.timeout_sec`.
pub const MIN_JOB_TIMEOUT_SEC: u64 = 30;
pub const MAX_JOB_TIMEOUT_SEC: u64 = 1800;

/// Tiempo límite pedido por la propia tarea (`options.timeout_sec`), acotado a 30–1800 s.
/// Un valor ausente o que no sea un número positivo se ignora (rige el de la cola).
pub fn job_timeout_from_options(options: &serde_json::Value) -> Option<Duration> {
    let v = options.get("timeout_sec")?;
    let secs = v
        .as_u64()
        // Los números con decimales (p. ej. 90.5) se redondean hacia abajo.
        .or_else(|| {
            v.as_f64()
                .filter(|f| f.is_finite() && *f > 0.0)
                .map(|f| f as u64)
        })?;
    Some(Duration::from_secs(
        secs.clamp(MIN_JOB_TIMEOUT_SEC, MAX_JOB_TIMEOUT_SEC),
    ))
}

/// Cola con `workers` tareas simultáneas como máximo.
pub struct JobQueue {
    // `Option` para poder apagar el runtime sin bloquear en `Drop`.
    rt: Option<Runtime>,
    runner: Arc<dyn JobRunner>,
    permits: Arc<Semaphore>,
    events: broadcast::Sender<JobEvent>,
    jobs: Arc<Mutex<HashMap<JobId, Entry>>>,
    /// Tiempo máximo de ejecución de cada tarea (desde que empieza, no desde que se encola).
    timeout: Option<Duration>,
}

impl JobQueue {
    /// Crea la cola (mínimo 1 worker). No necesita estar dentro de un runtime de tokio.
    ///
    /// # Panics
    /// Si el sistema no puede crear el runtime de tokio (agotamiento de hilos/recursos).
    pub fn new(workers: usize, runner: Arc<dyn JobRunner>) -> Self {
        let workers = workers.max(1);
        #[allow(clippy::expect_used)]
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("sp-jobs")
            .build()
            .expect("no se pudo crear el runtime de la cola");
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        Self {
            rt: Some(rt),
            runner,
            permits: Arc::new(Semaphore::new(workers)),
            events,
            jobs: Arc::new(Mutex::new(HashMap::new())),
            timeout: None,
        }
    }

    /// Fija el tiempo máximo por defecto de cada tarea; una tarea puede pedir el suyo con
    /// `options.timeout_sec` (ver [`job_timeout_from_options`]). Al vencer, `JobCtx::check` devuelve `Timeout` y la
    /// tarea termina con `Failed { code: timeout }`. Las tareas que no consultan `check` (o no
    /// usan [`JobCtx::wait_child`]) no se interrumpen: el límite es cooperativo. Un runner con
    /// varias partes puede repartirlo con [`JobCtx::child_with_deadline`] (p. ej. el de
    /// conversión da a cada archivo, y a cada entrada de un ZIP, su propio plazo).
    #[must_use]
    pub fn with_job_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Eventos desde ahora (suscríbete antes de `submit` para no perder `Queued`).
    /// Ver [`EVENT_CAPACITY`] sobre el comportamiento ante retraso.
    pub fn subscribe(&self) -> broadcast::Receiver<JobEvent> {
        self.events.subscribe()
    }

    /// Incluye tareas pendientes y en ejecución. Para cambiar políticas, el llamante
    /// debe serializar esta consulta con las nuevas admisiones.
    pub fn is_idle(&self) -> bool {
        lock(&self.jobs).is_empty()
    }

    /// Encola la tarea y emite `Queued`.
    pub fn submit(&self, spec: JobSpec) -> JobId {
        self.submit_with(spec, Arc::clone(&self.runner))
    }

    /// La misma cola y cancelación, con un ejecutor que conserva los recursos
    /// privados de esta tarea hasta su terminación.
    pub fn submit_with(&self, spec: JobSpec, runner: Arc<dyn JobRunner>) -> JobId {
        let id = JobId::new();
        let cancel = CancelToken::new();
        let wake = Arc::new(Notify::new());
        lock(&self.jobs).insert(
            id,
            Entry {
                cancel: cancel.clone(),
                wake: Arc::clone(&wake),
            },
        );
        let _ = self.events.send(JobEvent::Queued { id });

        let timeout = job_timeout_from_options(&spec.options).or(self.timeout);
        let task = Task {
            id,
            spec,
            cancel,
            wake,
            runner,
            permits: Arc::clone(&self.permits),
            events: self.events.clone(),
            jobs: Arc::clone(&self.jobs),
            timeout,
        };
        if let Some(rt) = &self.rt {
            rt.spawn(task.drive());
        }
        id
    }

    /// Cancela una tarea en cola (no llega a ejecutarse) o en ejecución (el runner ve el token).
    /// Id desconocido o ya terminado: no hace nada.
    pub fn cancel(&self, id: &JobId) {
        if let Some(entry) = lock(&self.jobs).get(id) {
            entry.cancel.cancel();
            entry.wake.notify_one();
        }
    }
}

impl Drop for JobQueue {
    fn drop(&mut self) {
        if let Some(rt) = self.rt.take() {
            rt.shutdown_background();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Task {
    id: JobId,
    spec: JobSpec,
    cancel: CancelToken,
    wake: Arc<Notify>,
    runner: Arc<dyn JobRunner>,
    permits: Arc<Semaphore>,
    events: broadcast::Sender<JobEvent>,
    jobs: Arc<Mutex<HashMap<JobId, Entry>>>,
    timeout: Option<Duration>,
}

impl Task {
    async fn drive(self) {
        let event = self.execute().await;
        // Suelta las reservas incluso en cancelaciones antes de tomar el turno.
        drop(self.runner);
        lock(&self.jobs).remove(&self.id);
        let _ = self.events.send(event);
    }

    async fn execute(&self) -> JobEvent {
        let id = self.id;
        let cancelled = JobEvent::Cancelled { id };

        // Esperar turno, pero despertar si se cancela mientras está en cola.
        let permit = tokio::select! {
            permit = Arc::clone(&self.permits).acquire_owned() => match permit {
                Ok(p) => p,
                Err(_) => return JobEvent::Failed { id, error: SpError::new(ErrorCode::EngineFailed) },
            },
            () = self.wake.notified() => return cancelled,
        };
        if self.cancel.is_cancelled() {
            return cancelled;
        }

        let runner = Arc::clone(&self.runner);
        let spec = self.spec.clone();
        let events = self.events.clone();
        let ctx = JobCtx {
            cancel: self.cancel.clone(),
            // El reloj empieza al obtener turno: esperar en cola no consume el tiempo límite.
            deadline: self.timeout.map(|t| Instant::now() + t),
            timeout: self.timeout,
            progress: Arc::new(move |fraction, stage| {
                let _ = events.send(JobEvent::Progress {
                    id,
                    fraction,
                    stage: stage.to_owned(),
                });
            }),
        };
        let joined = tokio::task::spawn_blocking(move || {
            catch_unwind(AssertUnwindSafe(|| runner.run(&spec, &ctx)))
        })
        .await;
        drop(permit);

        let result = match joined {
            Ok(Ok(result)) => result,
            Ok(Err(payload)) => Err(SpError::with_detail(
                ErrorCode::EngineFailed,
                panic_message(payload.as_ref()),
            )),
            Err(join_err) => Err(SpError::with_detail(
                ErrorCode::EngineFailed,
                join_err.to_string(),
            )),
        };

        match result {
            // Un runner que terminó con éxito ya produjo sus salidas: se entregan aunque la
            // cancelación llegue tarde (si no, quedarían archivos huérfanos con Cancelled).
            Ok(outcome) => JobEvent::Done { id, outcome },
            // Un fallo con la cancelación pedida (p. ej. proceso hijo matado) es una cancelación.
            _ if self.cancel.is_cancelled() => cancelled,
            Err(e) if e.code == ErrorCode::Cancelled => cancelled,
            Err(error) => JobEvent::Failed { id, error },
        }
    }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic sin mensaje".to_owned()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn slice_maps_progress_and_shares_cancellation() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let parent = JobCtx {
            progress: Arc::new(move |f, stage: &str| {
                log.lock().unwrap().push((f, stage.to_owned()))
            }),
            ..JobCtx::for_test(CancelToken::new())
        };

        let child = parent.slice(0.5, 1.0);
        child.progress(0.5, "mitad");
        child.progress(2.0, "fin");
        // Un trozo de un trozo sigue dentro del suyo.
        child.slice(0.0, 0.5).progress(1.0, "nieto");

        assert_eq!(
            *seen.lock().unwrap(),
            [
                (0.75, "mitad".to_owned()),
                (1.0, "fin".to_owned()),
                (0.75, "nieto".to_owned())
            ]
        );
        assert!(child.check().is_ok());
        parent.cancel.cancel();
        assert_eq!(child.check().unwrap_err().code, ErrorCode::Cancelled);
    }
}
