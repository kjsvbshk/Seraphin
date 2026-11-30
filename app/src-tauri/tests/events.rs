#![allow(clippy::unwrap_used)]

use seraphin_pdf_app_lib::events::pump;
use sp_core::{JobEvent, JobId};
use tokio::sync::broadcast;

fn tag(e: &JobEvent) -> &'static str {
    match e {
        JobEvent::Queued { .. } => "queued",
        JobEvent::Progress { .. } => "progress",
        JobEvent::Done { .. } => "done",
        JobEvent::Failed { .. } => "failed",
        JobEvent::Cancelled { .. } => "cancelled",
    }
}

#[tokio::test]
async fn pump_forwards_events_in_order_and_ends_on_close() {
    let (tx, rx) = broadcast::channel(16);
    let id = JobId::new();
    tx.send(JobEvent::Queued { id }).unwrap();
    tx.send(JobEvent::Progress {
        id,
        fraction: 0.5,
        stage: "x".into(),
    })
    .unwrap();
    tx.send(JobEvent::Cancelled { id }).unwrap();
    drop(tx);
    let mut seen = Vec::new();
    pump(rx, |e| seen.push(tag(&e))).await;
    assert_eq!(seen, ["queued", "progress", "cancelled"]);
}

#[tokio::test]
async fn pump_survives_lagged_receiver() {
    let (tx, rx) = broadcast::channel(2);
    let id = JobId::new();
    for _ in 0..5 {
        tx.send(JobEvent::Queued { id }).unwrap();
    }
    tx.send(JobEvent::Cancelled { id }).unwrap();
    drop(tx);
    let mut seen = Vec::new();
    pump(rx, |e| seen.push(tag(&e))).await;
    // Se pierden los más antiguos pero se sigue leyendo hasta el final.
    assert_eq!(seen.last(), Some(&"cancelled"));
    assert!(!seen.is_empty());
}

#[derive(Clone, Default)]
struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Buf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Buf {
    type Writer = Buf;
    fn make_writer(&'a self) -> Buf {
        self.clone()
    }
}

#[test]
fn failed_jobs_are_logged_with_code_and_engine_only() {
    use seraphin_pdf_app_lib::events::log_job_event;
    use sp_core::{ErrorCode, SpError};
    let buf = Buf::default();
    let sub = tracing_subscriber::fmt()
        .with_writer(buf.clone())
        .with_ansi(false)
        .finish();
    let id = JobId::new();
    let err = SpError::with_detail(ErrorCode::EngineFailed, r"C:\Users\ana\secreto.pdf")
        .with_engine("libre_office");
    tracing::subscriber::with_default(sub, || {
        log_job_event(&JobEvent::Failed { id, error: err });
        log_job_event(&JobEvent::Cancelled { id });
        log_job_event(&JobEvent::Queued { id });
    });
    let out = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
    assert!(out.contains("EngineFailed"), "{out}");
    assert!(out.contains("libre_office"), "{out}");
    assert!(!out.contains("secreto") && !out.contains("Users"), "{out}");
    assert_eq!(
        out.lines().count(),
        1,
        "solo los fallos se registran: {out}"
    );
}
