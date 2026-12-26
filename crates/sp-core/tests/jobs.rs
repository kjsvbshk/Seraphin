#![allow(clippy::unwrap_used)]

use sp_core::{
    CancelToken, ErrorCode, JobCtx, JobEvent, JobId, JobOutcome, JobQueue, JobRunner, JobSpec,
    OutputTarget, SpError, SpResult,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::broadcast::Receiver;

type RunFn = dyn Fn(&JobSpec, &JobCtx) -> SpResult<JobOutcome> + Send + Sync;

struct FakeRunner(Box<RunFn>);

impl JobRunner for FakeRunner {
    fn run(&self, spec: &JobSpec, ctx: &JobCtx) -> SpResult<JobOutcome> {
        (self.0)(spec, ctx)
    }
}

fn runner(
    f: impl Fn(&JobSpec, &JobCtx) -> SpResult<JobOutcome> + Send + Sync + 'static,
) -> Arc<dyn JobRunner> {
    Arc::new(FakeRunner(Box::new(f)))
}

fn spec(tool: &str) -> JobSpec {
    JobSpec {
        tool: tool.to_owned(),
        inputs: vec![PathBuf::from("in.pdf")],
        options: serde_json::Value::Null,
        output: OutputTarget::NextToInput,
    }
}

fn outcome(name: &str) -> JobOutcome {
    JobOutcome {
        outputs: vec![PathBuf::from(name)],
        engine: Some("fake".to_owned()),
        engines: vec!["fake".to_owned()],
        notices: Vec::new(),
    }
}

const WAIT: Duration = Duration::from_secs(10);

/// Espera (generosa) al siguiente evento.
fn next(rx: &mut Receiver<JobEvent>) -> JobEvent {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    rt.block_on(async {
        tokio::time::timeout(WAIT, rx.recv())
            .await
            .expect("timeout esperando evento")
            .expect("canal cerrado")
    })
}

fn id_of(e: &JobEvent) -> JobId {
    match e {
        JobEvent::Queued { id }
        | JobEvent::Progress { id, .. }
        | JobEvent::Done { id, .. }
        | JobEvent::Failed { id, .. }
        | JobEvent::Cancelled { id } => *id,
    }
}

fn is_terminal(e: &JobEvent) -> bool {
    matches!(
        e,
        JobEvent::Done { .. } | JobEvent::Failed { .. } | JobEvent::Cancelled { .. }
    )
}

thread_local! {
    /// Eventos de otras tareas leídos mientras se esperaba una: los recoge la siguiente espera.
    static SKIPPED: std::cell::RefCell<Vec<JobEvent>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Eventos del trabajo `id` hasta su evento terminal (inclusive). Los de otras tareas que lleguen
/// antes se guardan para la siguiente llamada: el orden entre tareas no está garantizado.
fn until_terminal(rx: &mut Receiver<JobEvent>, id: JobId) -> Vec<JobEvent> {
    let mut out = Vec::new();
    let mut pending: std::collections::VecDeque<JobEvent> = SKIPPED.with(|s| {
        let (mine, other): (Vec<_>, Vec<_>) = s.take().into_iter().partition(|e| id_of(e) == id);
        *s.borrow_mut() = other;
        mine.into()
    });
    loop {
        let e = pending.pop_front().unwrap_or_else(|| next(rx));
        if id_of(&e) != id {
            SKIPPED.with(|s| s.borrow_mut().push(e));
            continue;
        }
        let t = is_terminal(&e);
        out.push(e);
        if t {
            return out;
        }
    }
}

#[test]
fn submit_emits_queued_then_done_with_outputs() {
    let q = JobQueue::new(1, runner(|_, _| Ok(outcome("out.docx"))));
    let mut rx = q.subscribe();
    let id = q.submit(spec("pdf-to-word"));
    let events = until_terminal(&mut rx, id);
    assert!(matches!(events.first(), Some(JobEvent::Queued { .. })));
    match events.last().unwrap() {
        JobEvent::Done { outcome, .. } => {
            assert_eq!(outcome.outputs, vec![PathBuf::from("out.docx")]);
            assert_eq!(outcome.engine.as_deref(), Some("fake"));
        }
        other => panic!("esperaba Done, llegó {other:?}"),
    }
}

#[test]
fn progress_arrives_in_order_and_is_clamped() {
    let q = JobQueue::new(
        1,
        runner(|_, ctx| {
            ctx.progress(-1.0, "a");
            ctx.progress(0.5, "b");
            ctx.progress(7.0, "c");
            Ok(outcome("o"))
        }),
    );
    let mut rx = q.subscribe();
    let id = q.submit(spec("t"));
    let got: Vec<(f32, String)> = until_terminal(&mut rx, id)
        .into_iter()
        .filter_map(|e| match e {
            JobEvent::Progress {
                fraction, stage, ..
            } => Some((fraction, stage)),
            _ => None,
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (0.0, "a".to_owned()),
            (0.5, "b".to_owned()),
            (1.0, "c".to_owned())
        ]
    );
}

#[test]
fn runner_error_becomes_failed_with_same_code() {
    let q = JobQueue::new(1, runner(|_, _| Err(SpError::new(ErrorCode::CorruptPdf))));
    let mut rx = q.subscribe();
    let id = q.submit(spec("t"));
    match until_terminal(&mut rx, id).last().unwrap() {
        JobEvent::Failed { error, .. } => assert_eq!(error.code, ErrorCode::CorruptPdf),
        other => panic!("esperaba Failed, llegó {other:?}"),
    }
}

#[test]
fn cancel_running_job_emits_cancelled_not_failed() {
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let started_tx = Mutex::new(started_tx);
    let q = JobQueue::new(
        1,
        runner(move |_, ctx| {
            started_tx.lock().unwrap().send(()).unwrap();
            let deadline = Instant::now() + WAIT;
            while !ctx.cancel.is_cancelled() {
                assert!(Instant::now() < deadline, "nunca vio la cancelación");
                std::thread::sleep(Duration::from_millis(2));
            }
            ctx.cancel.check()?;
            Ok(outcome("no"))
        }),
    );
    let mut rx = q.subscribe();
    assert!(q.is_idle());
    let id = q.submit(spec("t"));
    started_rx.recv_timeout(WAIT).unwrap();
    assert!(!q.is_idle());
    q.cancel(&id);
    let last = until_terminal(&mut rx, id).pop().unwrap();
    assert!(q.is_idle());
    assert!(matches!(last, JobEvent::Cancelled { .. }), "{last:?}");
}

/// La cola suelta el turno antes de emitir el evento final: la siguiente tarea puede terminar
/// antes de que llegue el `Done` de la anterior. Esperar una no puede perder los eventos de otra.
#[test]
fn waiting_for_one_job_keeps_the_events_of_another() {
    let (tx, mut rx) = tokio::sync::broadcast::channel(16);
    let (a, b) = (JobId::new(), JobId::new());
    for id in [b, a] {
        tx.send(JobEvent::Done {
            id,
            outcome: outcome("x"),
        })
        .unwrap();
    }
    assert!(matches!(
        until_terminal(&mut rx, a).pop().unwrap(),
        JobEvent::Done { .. }
    ));
    assert!(matches!(
        until_terminal(&mut rx, b).pop().unwrap(),
        JobEvent::Done { .. }
    ));
}

#[test]
fn cancel_after_runner_returned_ok_reports_done_with_outputs() {
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let started_tx = Mutex::new(started_tx);
    let go_rx = Mutex::new(go_rx);
    let q = JobQueue::new(
        1,
        runner(move |_, _| {
            started_tx.lock().unwrap().send(()).unwrap();
            go_rx.lock().unwrap().recv_timeout(WAIT).unwrap();
            Ok(outcome("late"))
        }),
    );
    let mut rx = q.subscribe();
    let id = q.submit(spec("t"));
    started_rx.recv_timeout(WAIT).unwrap();
    q.cancel(&id);
    go_tx.send(()).unwrap();
    let last = until_terminal(&mut rx, id).pop().unwrap();
    // El runner ya terminó con éxito: sus salidas existen, así que se entregan (Done), no se
    // reporta Cancelled dejando archivos huérfanos.
    match last {
        JobEvent::Done { outcome, .. } => assert_eq!(outcome.outputs, vec![PathBuf::from("late")]),
        other => panic!("esperaba Done, llegó {other:?}"),
    }
}

#[test]
fn cancel_queued_job_never_runs() {
    let ran = Arc::new(AtomicUsize::new(0));
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let started_tx = Mutex::new(started_tx);
    let go_rx = Mutex::new(go_rx);
    let ran2 = Arc::clone(&ran);
    let q = JobQueue::new(
        1,
        runner(move |s, _| {
            ran2.fetch_add(1, Ordering::SeqCst);
            if s.tool == "blocker" {
                started_tx.lock().unwrap().send(()).unwrap();
                go_rx.lock().unwrap().recv_timeout(WAIT).unwrap();
            }
            Ok(outcome("o"))
        }),
    );
    let mut rx = q.subscribe();
    let a = q.submit(spec("blocker"));
    started_rx.recv_timeout(WAIT).unwrap();
    let b = q.submit(spec("victim"));
    q.cancel(&b);
    let last_b = until_terminal(&mut rx, b).pop().unwrap();
    assert!(matches!(last_b, JobEvent::Cancelled { .. }), "{last_b:?}");
    go_tx.send(()).unwrap();
    let last_a = until_terminal(&mut rx, a).pop().unwrap();
    assert!(matches!(last_a, JobEvent::Done { .. }));
    assert_eq!(
        ran.load(Ordering::SeqCst),
        1,
        "la tarea cancelada no debió ejecutarse"
    );
}

#[test]
fn never_more_than_workers_run_at_once() {
    let current = Arc::new(AtomicUsize::new(0));
    let max = Arc::new(AtomicUsize::new(0));
    let (c, m) = (Arc::clone(&current), Arc::clone(&max));
    let q = JobQueue::new(
        2,
        runner(move |_, _| {
            let now = c.fetch_add(1, Ordering::SeqCst) + 1;
            m.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(40));
            c.fetch_sub(1, Ordering::SeqCst);
            Ok(outcome("o"))
        }),
    );
    let mut rx = q.subscribe();
    let ids: Vec<JobId> = (0..5).map(|_| q.submit(spec("slow"))).collect();
    let mut done = 0;
    while done < ids.len() {
        if matches!(next(&mut rx), JobEvent::Done { .. }) {
            done += 1;
        }
    }
    let peak = max.load(Ordering::SeqCst);
    assert!((1..=2).contains(&peak), "pico de concurrencia: {peak}");
}

#[test]
fn panicking_runner_fails_with_engine_failed_and_queue_survives() {
    let q = JobQueue::new(
        1,
        runner(|s, _| {
            if s.tool == "boom" {
                panic!("kaboom");
            }
            Ok(outcome("ok"))
        }),
    );
    let mut rx = q.subscribe();
    let bad = q.submit(spec("boom"));
    match until_terminal(&mut rx, bad).last().unwrap() {
        JobEvent::Failed { error, .. } => {
            assert_eq!(error.code, ErrorCode::EngineFailed);
            assert_eq!(error.detail.as_deref(), Some("kaboom"));
        }
        other => panic!("esperaba Failed, llegó {other:?}"),
    }
    let good = q.submit(spec("fine"));
    let last = until_terminal(&mut rx, good).pop().unwrap();
    assert!(matches!(last, JobEvent::Done { .. }));
}

#[test]
fn events_serialize_with_kind_tag_and_string_id() {
    let id = JobId::new();
    let v = serde_json::to_value(JobEvent::Cancelled { id }).unwrap();
    assert_eq!(v["kind"], "cancelled");
    assert_eq!(v["id"], id.to_string());
    let f = serde_json::to_value(JobEvent::Failed {
        id,
        error: SpError::with_detail(ErrorCode::Password, "x"),
    })
    .unwrap();
    assert_eq!(f["kind"], "failed");
    assert_eq!(f["error"]["code"], "password");
    assert_eq!(
        f["error"]["message"],
        "El archivo está protegido con contraseña."
    );
    assert_eq!(f["error"]["detail"], "x");
}

#[test]
fn for_test_ctx_works_without_a_queue() {
    let token = CancelToken::new();
    let ctx = JobCtx::for_test(token.clone());
    ctx.progress(0.3, "x");
    token.cancel();
    assert!(ctx.cancel.is_cancelled());
}

#[test]
fn job_timeout_fails_with_timeout_code_via_ctx_check() {
    let q = JobQueue::new(
        1,
        runner(|_, ctx| {
            let limit = Instant::now() + WAIT;
            loop {
                ctx.check()?;
                assert!(Instant::now() < limit, "el tiempo límite nunca venció");
                std::thread::sleep(Duration::from_millis(2));
            }
        }),
    )
    .with_job_timeout(Duration::from_millis(50));
    let mut rx = q.subscribe();
    let id = q.submit(spec("t"));
    let last = until_terminal(&mut rx, id).pop().unwrap();
    match last {
        JobEvent::Failed { error, .. } => assert_eq!(error.code, ErrorCode::Timeout),
        other => panic!("{other:?}"),
    }
}

#[test]
fn queue_wait_does_not_consume_the_job_timeout() {
    let q = JobQueue::new(
        1,
        runner(|spec, ctx| {
            if spec.tool == "slow" {
                std::thread::sleep(Duration::from_millis(150));
            }
            ctx.check()?;
            Ok(outcome("ok"))
        }),
    )
    .with_job_timeout(Duration::from_millis(500));
    let mut rx = q.subscribe();
    let a = q.submit(spec("slow"));
    let b = q.submit(spec("fast"));
    assert!(matches!(
        until_terminal(&mut rx, a).pop().unwrap(),
        JobEvent::Done { .. }
    ));
    assert!(matches!(
        until_terminal(&mut rx, b).pop().unwrap(),
        JobEvent::Done { .. }
    ));
}

#[test]
fn ctx_check_reports_cancel_before_timeout() {
    let cancel = CancelToken::new();
    let ctx = JobCtx::for_test_with_timeout(cancel.clone(), Duration::ZERO);
    assert_eq!(ctx.check().unwrap_err().code, ErrorCode::Timeout);
    assert_eq!(ctx.remaining(), Some(Duration::ZERO));
    cancel.cancel();
    assert_eq!(ctx.check().unwrap_err().code, ErrorCode::Cancelled);
    assert_eq!(JobCtx::for_test(CancelToken::new()).remaining(), None);
}

#[test]
fn child_ctx_has_its_own_deadline_and_shares_cancellation() {
    let cancel = CancelToken::new();
    let ctx = JobCtx::for_test_with_timeout(cancel.clone(), Duration::ZERO);
    assert_eq!(ctx.timeout(), Some(Duration::ZERO));
    // Sin plazo: el padre ya venció, el hijo no.
    let free = ctx.child_with_deadline(None);
    assert!(free.check().is_ok());
    assert_eq!(free.remaining(), None);
    // Plazo propio que empieza ahora.
    let child = ctx.child_with_deadline(Some(Duration::from_secs(60)));
    assert!(child.check().is_ok());
    assert!(child.remaining().unwrap() > Duration::from_secs(50));
    assert_eq!(child.timeout(), Some(Duration::from_secs(60)));
    // La cancelación del padre llega a los hijos.
    cancel.cancel();
    assert_eq!(free.check().unwrap_err().code, ErrorCode::Cancelled);
    assert_eq!(child.check().unwrap_err().code, ErrorCode::Cancelled);
}

/// Proceso hijo de larga duración.
fn sleeper() -> std::process::Child {
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("ping");
        c.args(["-n", "30", "127.0.0.1"]);
        c
    } else {
        let mut c = std::process::Command::new("sleep");
        c.arg("30");
        c
    };
    cmd.stdout(std::process::Stdio::null()).spawn().unwrap()
}

#[test]
fn wait_child_kills_the_process_on_timeout_and_on_cancel() {
    let ctx = JobCtx::for_test_with_timeout(CancelToken::new(), Duration::from_millis(100));
    let mut child = sleeper();
    let t0 = Instant::now();
    let err = ctx
        .wait_child(&mut child, Duration::from_millis(10))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout);
    assert!(t0.elapsed() < Duration::from_secs(10), "no esperó al hijo");
    assert!(
        child.try_wait().unwrap().is_some(),
        "el hijo quedó huérfano"
    );

    let cancel = CancelToken::new();
    let ctx = JobCtx::for_test(cancel.clone());
    let mut child = sleeper();
    cancel.cancel();
    let err = ctx
        .wait_child(&mut child, Duration::from_millis(10))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert!(child.try_wait().unwrap().is_some());
}

#[test]
fn wait_child_returns_the_exit_status_when_it_finishes() {
    let ctx = JobCtx::for_test(CancelToken::new());
    // Un proceso corto que termina bien.
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("ping");
        c.args(["-n", "1", "127.0.0.1"]);
        c
    } else {
        std::process::Command::new("true")
    };
    let mut child = cmd.stdout(std::process::Stdio::null()).spawn().unwrap();
    let status = ctx
        .wait_child(&mut child, Duration::from_millis(10))
        .unwrap();
    assert!(status.success());
}

#[test]
fn outcome_without_engines_deserializes_with_empty_list() {
    let o: JobOutcome =
        serde_json::from_value(serde_json::json!({ "outputs": ["a.pdf"], "engine": null }))
            .unwrap();
    assert!(o.engines.is_empty());
    assert!(o.notices.is_empty());
}

fn spec_with_timeout(value: serde_json::Value) -> JobSpec {
    JobSpec {
        options: serde_json::json!({ "timeout_sec": value }),
        ..spec("t")
    }
}

#[test]
fn timeout_sec_option_is_clamped_to_30_1800() {
    use sp_core::job_timeout_from_options as parse;
    let secs =
        |v: serde_json::Value| parse(&serde_json::json!({ "timeout_sec": v })).map(|d| d.as_secs());
    assert_eq!(secs(serde_json::json!(180)), Some(180));
    assert_eq!(secs(serde_json::json!(1)), Some(30));
    assert_eq!(secs(serde_json::json!(99999)), Some(1800));
    assert_eq!(secs(serde_json::json!(90.7)), Some(90));
    assert_eq!(secs(serde_json::json!("x")), None);
    assert_eq!(secs(serde_json::json!(-5)), None);
    assert_eq!(parse(&serde_json::Value::Null), None);
}

#[test]
fn job_timeout_option_sets_the_per_job_deadline() {
    let q = JobQueue::new(
        1,
        runner(|_, ctx| {
            let left = ctx.remaining().expect("debe haber tiempo límite");
            assert!(
                left > Duration::from_secs(25) && left <= Duration::from_secs(30),
                "{left:?}"
            );
            Ok(outcome("ok"))
        }),
    );
    let mut rx = q.subscribe();
    // 1 s se acota al mínimo de 30 s.
    let id = q.submit(spec_with_timeout(serde_json::json!(1)));
    assert!(matches!(
        until_terminal(&mut rx, id).pop().unwrap(),
        JobEvent::Done { .. }
    ));
}

#[test]
fn job_timeout_option_overrides_the_queue_default() {
    let q = JobQueue::new(
        1,
        runner(|_, ctx| {
            let left = ctx.remaining().expect("debe haber tiempo límite");
            assert!(left > Duration::from_secs(100), "{left:?}");
            Ok(outcome("ok"))
        }),
    )
    .with_job_timeout(Duration::from_millis(50));
    let mut rx = q.subscribe();
    let id = q.submit(spec_with_timeout(serde_json::json!(180)));
    assert!(matches!(
        until_terminal(&mut rx, id).pop().unwrap(),
        JobEvent::Done { .. }
    ));
}

#[test]
fn invalid_timeout_option_means_no_deadline_without_queue_default() {
    let q = JobQueue::new(
        1,
        runner(|_, ctx| {
            assert!(ctx.remaining().is_none(), "no debe haber tiempo límite");
            Ok(outcome("ok"))
        }),
    );
    let mut rx = q.subscribe();
    for v in [
        serde_json::json!(-5),
        serde_json::json!("x"),
        serde_json::json!(null),
    ] {
        let id = q.submit(spec_with_timeout(v));
        assert!(matches!(
            until_terminal(&mut rx, id).pop().unwrap(),
            JobEvent::Done { .. }
        ));
    }
}

/// Lo que el usuario escribe o dibuja tampoco sale en `Debug`, ni las contraseñas.
#[test]
fn debug_hides_passwords_and_typed_content() {
    let spec = JobSpec {
        options: serde_json::json!({
            "op": "edit",
            "items": [{ "page": 1, "element": { "type": "text", "text": "SECRETO-texto" } }],
            "values": { "nombre": ["SECRETO-valor"] },
            "content": { "kind": "text", "text": "SECRETO-marca" },
            "add": [{ "page": 1, "mark": { "type": "note", "text": "SECRETO-nota" } }],
            "pfx_password": "SECRETO-certificado",
            "reason": "SECRETO-motivo",
            "location": "SECRETO-lugar",
            "password": "SECRETO-clave",
        }),
        ..spec("docops")
    };

    let shown = format!("{spec:?} {spec:#?}");

    assert!(!shown.contains("SECRETO"), "{shown}");
    assert!(
        shown.contains("edit") && shown.contains("docops"),
        "{shown}"
    );
}
