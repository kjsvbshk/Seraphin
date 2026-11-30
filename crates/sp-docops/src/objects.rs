//! Los objetos de un PDF tal como los cuenta `qpdf --json`, y cómo cambiarlos con
//! `--update-from-json`.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::Path;

use serde::Deserialize;
use serde_json::{Map, Value, json};
use sp_core::{ErrorCode, SpError, SpResult};
use sp_organize::path_text;

use crate::job::{Job, password_arg, unreadable};

/// La clave `qpdf` del informe: `[cabecera, objetos]`, sin los datos de los flujos.
pub(crate) type RawObjects = (Value, BTreeMap<String, Entry>);

#[derive(Deserialize)]
pub(crate) struct Entry {
    /// `None` en los flujos.
    value: Option<Value>,
}

/// Los objetos de un documento.
pub(crate) struct Objects {
    header: Value,
    /// Por referencia (`«12 0 R»`); `None` = es un flujo.
    pub all: BTreeMap<String, Option<Value>>,
    pub trailer: Value,
}

impl Objects {
    /// `None` si el informe de qpdf no se puede leer.
    pub fn read(job: &mut Job<'_>, source: &str, password: Option<&str>) -> SpResult<Option<Self>> {
        #[derive(Deserialize)]
        struct Report {
            qpdf: RawObjects,
        }
        let report = job.json::<Report>(source, password, &["--json-key=qpdf"])?;
        Ok(report.map(|r| Self::new(r.qpdf)))
    }

    pub fn new((header, entries): RawObjects) -> Self {
        let mut all = BTreeMap::new();
        let mut trailer = Value::Null;
        for (key, entry) in entries {
            // Las claves son «obj:12 0 R» y «trailer».
            match key.strip_prefix("obj:") {
                Some(reference) => {
                    all.insert(reference.to_owned(), entry.value);
                }
                None => trailer = entry.value.unwrap_or_default(),
            }
        }
        Self {
            header,
            all,
            trailer,
        }
    }

    /// El valor al que apunta `value`, o él mismo si no es una referencia a un objeto que no sea
    /// un flujo.
    pub fn resolve<'a>(&'a self, value: &'a Value) -> &'a Value {
        value
            .as_str()
            .and_then(|reference| self.all.get(reference))
            .and_then(Option::as_ref)
            .unwrap_or(value)
    }

    /// El valor del objeto `reference` (`«12 0 R»`); `null` si no está o es un flujo.
    pub fn resolve_ref<'a>(&'a self, reference: &str) -> &'a Value {
        static NULL: Value = Value::Null;
        self.all
            .get(reference)
            .and_then(Option::as_ref)
            .unwrap_or(&NULL)
    }

    /// La entrada `key` del diccionario `value`, siguiendo referencias; `null` si no está.
    pub fn get<'a>(&'a self, value: &'a Value, key: &str) -> &'a Value {
        static NULL: Value = Value::Null;
        self.resolve(value)
            .get(key)
            .map_or(&NULL, |v| self.resolve(v))
    }

    pub fn is_stream(&self, value: &Value) -> bool {
        value
            .as_str()
            .is_some_and(|reference| matches!(self.all.get(reference), Some(None)))
    }

    /// El primer número de objeto libre.
    pub fn next_id(&self) -> u64 {
        self.header["maxobjectid"].as_u64().unwrap_or(0) + 1
    }

    /// El JSON de `--update-from-json`, si hay algo que cambiar. `changes` lleva
    /// `"obj:12 0 R": { "value": … }`.
    pub fn update(&self, changes: Map<String, Value>) -> Option<Value> {
        (!changes.is_empty()).then(|| json!({ "qpdf": [self.header, changes] }))
    }
}

/// Sin poder leer la estructura no se puede garantizar el resultado.
pub(crate) fn unreviewable() -> SpError {
    SpError::with_user_detail(
        ErrorCode::InvalidOutput,
        "No se pudo revisar la estructura del PDF: no se generó ninguna copia.",
    )
}

/// `qpdf source [--update-from-json] options target`.
pub(crate) fn rewrite(
    job: &mut Job<'_>,
    source: &str,
    password: Option<&str>,
    update: Option<Value>,
    options: &[String],
    target: &Path,
) -> SpResult<()> {
    let mut args: Vec<String> = password_arg(password).into_iter().collect();
    args.push(source.to_owned());
    let changes = job.work.path().join("cambios.json");
    if let Some(update) = update {
        serde_json::to_writer(File::create_new(&changes)?, &update).map_err(|_| unreadable())?;
        args.push(format!("--update-from-json={}", path_text(&changes)?));
    }
    args.extend_from_slice(options);
    args.push(path_text(target)?.to_owned());
    let result = job.qpdf(&args);
    // Lleva contenido del documento; si no se puede borrar, se va con el temporal.
    let _ = fs::remove_file(&changes);
    result.map(drop)
}
