//! Recursos de sesión de la ventana principal. La interfaz recibe únicamente
//! identificadores opacos y un nombre de presentación, nunca un temporal.
use super::{Attempt, RevisionId, Session, SessionStatus, stale};
use crate::{
    ErrorCode, JobCtx, JobOutcome, JobRunner, JobSpec, OutputTarget, SpError, SpResult,
    TempWorkspace,
};
use serde::Serialize;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_HISTORY: usize = 32;

pub struct Snapshot {
    _area: TempWorkspace,
    path: PathBuf,
    size: u64,
}

impl Snapshot {
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn take(area: TempWorkspace, path: PathBuf) -> SpResult<Self> {
        if path.parent() != Some(area.path())
            || !path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("pdf"))
        {
            return Err(SpError::new(ErrorCode::InvalidOutput));
        }
        let meta = fs::symlink_metadata(&path)?;
        if !meta.is_file() || meta.len() == 0 {
            return Err(SpError::new(ErrorCode::InvalidOutput));
        }
        Ok(Self {
            _area: area,
            path,
            size: meta.len(),
        })
    }
}

#[derive(Serialize)]
pub struct Cursor {
    #[serde(flatten)]
    pub status: SessionStatus,
    pub handle: String,
    pub name: String,
}

pub struct Document {
    history: Session<Snapshot>,
    name: String,
}

fn quota() -> SpError {
    SpError::with_user_detail(
        ErrorCode::TooLarge,
        "Se alcanzó el límite de la sesión. Finaliza la copia antes de continuar.",
    )
}

impl Document {
    /// Solo se llama con el origen validado por Rust. Cada revisión conserva su propia carpeta.
    pub fn open(source: &Path) -> SpResult<Self> {
        let area = TempWorkspace::new("sp-session")?;
        let path = area.path().join("documento.pdf");
        let mut file = File::open(source)?;
        let size = file.metadata()?.len();
        if size > MAX_BYTES {
            return Err(quota());
        }
        let mut out = File::create_new(&path)?;
        if std::io::copy(&mut Read::by_ref(&mut file).take(size + 1), &mut out)? != size {
            return Err(SpError::new(ErrorCode::InvalidOutput));
        }
        drop(out);
        Ok(Self {
            history: Session::new(Snapshot::take(area, path)?, MAX_HISTORY),
            name: source
                .file_name()
                .ok_or_else(stale)?
                .to_string_lossy()
                .into_owned(),
        })
    }

    pub fn cursor(&self) -> Cursor {
        let status = self.history.status();
        let handle = format!(
            "sp-session://{}/{}/{}",
            status.session.0, status.revision.0, self.name
        );
        Cursor {
            status,
            handle,
            name: self.name.clone(),
        }
    }

    pub fn current(&self) -> SpResult<Arc<Snapshot>> {
        self.history.read(self.history.current.id)
    }

    pub fn resolve(&self, handle: &str) -> SpResult<Arc<Snapshot>> {
        if handle != self.cursor().handle {
            return Err(stale());
        }
        self.current()
    }

    pub fn undo(&mut self, revision: RevisionId) -> SpResult<Cursor> {
        self.history.undo(revision)?;
        Ok(self.cursor())
    }

    pub fn redo(&mut self, revision: RevisionId) -> SpResult<Cursor> {
        self.history.redo(revision)?;
        Ok(self.cursor())
    }

    fn install(&mut self, attempt: Attempt, candidate: Snapshot) -> SpResult<()> {
        let size = self
            .history
            .past
            .iter()
            .map(|r| r.resource.size)
            .sum::<u64>()
            + self.history.current.resource.size;
        if candidate.size > MAX_BYTES.saturating_sub(size) || self.history.past.len() >= MAX_HISTORY
        {
            return Err(quota());
        }
        self.history.commit(attempt, candidate, false)
    }
}

pub type SharedDocument = Arc<Mutex<Document>>;

pub trait CheckPdf: Send + Sync {
    fn check(&self, path: &Path) -> SpResult<()>;
}

/// La reserva pertenece al ejecutor. Se revierte al soltarlo si no hubo confirmación.
pub struct Change {
    document: SharedDocument,
    attempt: Attempt,
    operation: Operation,
}

enum Operation {
    Apply(Arc<dyn JobRunner>, Arc<dyn CheckPdf>),
    Finish(PathBuf),
    Export(Arc<dyn JobRunner>),
}

fn lock(document: &SharedDocument) -> std::sync::MutexGuard<'_, Document> {
    document.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Change {
    fn reserve(
        document: SharedDocument,
        revision: RevisionId,
        operation: Operation,
    ) -> SpResult<Self> {
        let attempt = lock(&document).history.begin(revision)?;
        Ok(Self {
            document,
            attempt,
            operation,
        })
    }

    pub fn apply(
        document: SharedDocument,
        revision: RevisionId,
        runner: Arc<dyn JobRunner>,
        check: Arc<dyn CheckPdf>,
    ) -> SpResult<Self> {
        Self::reserve(document, revision, Operation::Apply(runner, check))
    }

    pub fn export(
        document: SharedDocument,
        revision: RevisionId,
        runner: Arc<dyn JobRunner>,
    ) -> SpResult<Self> {
        Self::reserve(document, revision, Operation::Export(runner))
    }

    pub fn finish(
        document: SharedDocument,
        revision: RevisionId,
        folder: PathBuf,
    ) -> SpResult<Self> {
        Self::reserve(document, revision, Operation::Finish(folder))
    }
}

impl Drop for Change {
    fn drop(&mut self) {
        let _ = lock(&self.document).history.abort(self.attempt);
    }
}

impl JobRunner for Change {
    fn run(&self, spec: &JobSpec, ctx: &JobCtx) -> SpResult<JobOutcome> {
        ctx.check()?;
        let current = lock(&self.document).history.read(self.attempt.base)?;
        match &self.operation {
            Operation::Apply(runner, check) => {
                let area = TempWorkspace::new("sp-session")?;
                let mut work = spec.clone();
                work.output = OutputTarget::Folder(area.path().to_owned());
                let mut result = runner.run(&work, ctx)?;
                ctx.check()?;
                if result.outputs.len() != 1 {
                    return Err(SpError::new(ErrorCode::InvalidOutput));
                }
                let path = result.outputs.pop().ok_or_else(stale)?;
                let candidate = Snapshot::take(area, path)?;
                check.check(candidate.path())?;
                ctx.check()?;
                lock(&self.document).install(self.attempt, candidate)?;
                Ok(result)
            }
            Operation::Export(runner) => {
                if !matches!(spec.output, OutputTarget::Folder(_)) {
                    return Err(SpError::new(ErrorCode::InvalidOutput));
                }
                let result = runner.run(spec, ctx)?;
                lock(&self.document).history.abort(self.attempt)?;
                Ok(result)
            }
            Operation::Finish(folder) => {
                let name = lock(&self.document).name.clone();
                let output = publish(&current, &name, folder, ctx)?;
                lock(&self.document).history.delivered(self.attempt)?;
                Ok(JobOutcome {
                    outputs: vec![output],
                    engine: None,
                    engines: vec![],
                    notices: vec![],
                })
            }
        }
    }
}

fn publish(current: &Snapshot, name: &str, folder: &Path, ctx: &JobCtx) -> SpResult<PathBuf> {
    let area = TempWorkspace::new_in(folder, "sp-delivery")?;
    let staged = area.path().join("copia.tmp");
    let mut output = File::create_new(&staged)?;
    let mut input = File::open(current.path())?;
    let mut buffer = vec![0u8; 256 * 1024];
    let mut written = 0u64;
    loop {
        ctx.check()?;
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        output.write_all(&buffer[..n])?;
        written += n as u64;
        ctx.progress(written as f32 / current.size as f32, "guardando");
    }
    output.sync_all()?;
    drop(output);
    if written != current.size {
        return Err(SpError::new(ErrorCode::InvalidOutput));
    }
    let target = OutputTarget::Folder(folder.to_owned());
    for path in crate::paths::candidates(Path::new(name), "-final", "pdf", &target) {
        ctx.check()?;
        match fs::hard_link(&staged, &path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                return Err(SpError::with_user_detail(
                    ErrorCode::Io,
                    "No se pudo publicar la copia. Elige una carpeta local con escritura y soporte de enlaces físicos, como NTFS.",
                ));
            }
        }
    }
    Err(SpError::new(ErrorCode::Io))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::CancelToken;

    struct Fixture;
    impl JobRunner for Fixture {
        fn run(&self, spec: &JobSpec, _: &JobCtx) -> SpResult<JobOutcome> {
            let OutputTarget::Folder(dir) = &spec.output else {
                return Err(stale());
            };
            let path = dir.join("nueva.pdf");
            fs::write(&path, "nueva")?;
            Ok(JobOutcome {
                outputs: vec![path],
                engine: None,
                engines: vec![],
                notices: vec![],
            })
        }
    }
    impl CheckPdf for Fixture {
        fn check(&self, path: &Path) -> SpResult<()> {
            assert_eq!(fs::read(path)?, b"nueva");
            Ok(())
        }
    }

    #[test]
    fn private_revisions_deliver_once_without_replacing_a_collision() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("entrada.pdf");
        fs::write(&path, "base").unwrap();
        let doc = Arc::new(Mutex::new(Document::open(&path).unwrap()));
        let before = lock(&doc).cursor();
        let spec = JobSpec {
            tool: "docops".into(),
            options: serde_json::Value::Null,
            inputs: vec![path.clone()],
            output: OutputTarget::NextToInput,
        };
        let ctx = JobCtx::for_test(CancelToken::new());
        let apply = || {
            Change::apply(
                doc.clone(),
                before.status.revision,
                Arc::new(Fixture),
                Arc::new(Fixture),
            )
            .unwrap()
        };
        let cancelled = JobCtx::for_test(CancelToken::new());
        cancelled.cancel.cancel();
        assert!(apply().run(&spec, &cancelled).is_err());
        assert!(!lock(&doc).cursor().status.busy);
        let result = apply().run(&spec, &ctx).unwrap();
        assert!(result.outputs.is_empty());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert!(lock(&doc).resolve(&before.handle).is_err());
        let revision = lock(&doc).cursor().status.revision;
        lock(&doc).undo(revision).unwrap();
        assert_eq!(
            fs::read(lock(&doc).current().unwrap().path()).unwrap(),
            b"base"
        );
        lock(&doc).redo(before.status.revision).unwrap();
        let temp = lock(&doc).current().unwrap().path().to_owned();
        let collision = dir.path().join("entrada-final.pdf");
        fs::write(&collision, "previa").unwrap();
        let finish = Change::finish(doc.clone(), revision, dir.path().to_owned()).unwrap();
        let result = finish.run(&spec, &ctx).unwrap();
        assert_eq!(fs::read(&result.outputs[0]).unwrap(), b"nueva");
        assert_eq!(fs::read(collision).unwrap(), b"previa");
        assert_eq!(fs::read(path).unwrap(), b"base");
        assert!(!lock(&doc).cursor().status.dirty);
        drop(finish);
        drop(doc);
        assert!(!temp.exists());
    }
}
