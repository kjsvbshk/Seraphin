//! Una tarea en curso: qpdf, su temporal y si hubo avisos.

use std::fs::File;
use std::io::BufReader;

use serde::de::DeserializeOwned;
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TempWorkspace};
use sp_organize::{BAD_JSON, Qpdf, path_text};

pub(crate) struct Job<'a> {
    pub qpdf: &'a Qpdf,
    pub ctx: &'a JobCtx,
    pub work: TempWorkspace,
    /// qpdf tuvo que reparar o ignorar algo.
    pub warned: bool,
}

impl Job<'_> {
    /// Ejecuta qpdf y devuelve su salida estándar.
    pub fn qpdf(&mut self, args: &[String]) -> SpResult<String> {
        let run = self.qpdf.run(args, self.ctx)?;
        self.warned |= run.warnings;
        Ok(run.stdout)
    }

    /// `qpdf --json` de `input` con las claves `keys`. Va a un archivo del temporal porque con
    /// documentos grandes no cabe en la salida estándar, y se borra enseguida: lleva contenido del
    /// documento. `None` si lo que escribe qpdf no es JSON (le pasa con algunos números mal
    /// formados del PDF).
    pub fn json<T: DeserializeOwned>(
        &mut self,
        input: &str,
        password: Option<&str>,
        keys: &[&str],
    ) -> SpResult<Option<T>> {
        let json = self.work.path().join("informe.json");
        let mut args: Vec<String> = password_arg(password).into_iter().collect();
        args.push("--json=2".to_owned());
        args.extend(keys.iter().map(|&k| k.to_owned()));
        args.push(input.to_owned());
        args.push(path_text(&json)?.to_owned());
        let report = match self.qpdf(&args) {
            Ok(_) => match serde_json::from_reader(BufReader::new(File::open(&json)?)) {
                Ok(report) => Ok(Some(report)),
                Err(e) if e.is_syntax() || e.is_eof() => Ok(None),
                // Sin el texto del error: podría citar contenido del documento.
                Err(_) => Err(unreadable()),
            },
            Err(e) if e.detail.as_deref() == Some(BAD_JSON) => Ok(None),
            Err(e) => Err(e),
        };
        // Si no se puede borrar, se va con el temporal.
        let _ = std::fs::remove_file(&json);
        report
    }
}

pub(crate) fn unreadable() -> SpError {
    SpError::with_detail(ErrorCode::EngineFailed, "informe de qpdf ilegible")
}

pub(crate) fn password_arg(password: Option<&str>) -> Option<String> {
    password.map(|p| format!("--password={p}"))
}
