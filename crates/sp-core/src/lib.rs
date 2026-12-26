//! Núcleo común de Seraphin PDF: errores, rutas de salida, temporales, cancelación y cola de tareas.

mod cancel;
mod error;
mod jobs;
mod localpath;
mod paths;
mod process;
pub mod session;
mod workspace;

pub use cancel::CancelToken;
pub use error::{ErrorCode, SpError, SpResult};
pub use jobs::{
    JobCtx, JobEvent, JobId, JobOutcome, JobQueue, JobRunner, JobSpec, job_timeout_from_options,
};
pub use localpath::{is_canonical_local_disk_path, is_local_disk_path, is_network_path};
pub use paths::{OutputTarget, create_output, create_output_dir, output_path};
pub use process::{TreeGuard, process_alive, sweep_orphan_process_groups};
pub use workspace::{TempWorkspace, remove_dir_no_follow, sweep_stale_workspaces};
