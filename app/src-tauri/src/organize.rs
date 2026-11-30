//! Tarea `organize` (unir, dividir, extraer, borrar, rotar y ordenar páginas): adaptador fino
//! sobre `sp_organize::run`. Las contraseñas llegan en `options.passwords` (una por entrada) y
//! solo viven el tiempo de ejecutar la tarea; nunca se registran.

use serde_json::{Map, Value};
use sp_core::{ErrorCode, JobCtx, JobOutcome, JobRunner, JobSpec, SpError, SpResult};
use sp_organize::{Input, Operation, Qpdf};
use std::path::Path;
use std::sync::Arc;

/// Nombre de la herramienta en `JobSpec.tool`.
pub const TOOL: &str = "organize";

/// Tope de entradas por tarea.
pub const MAX_INPUTS: usize = 500;

fn unsupported(detail: impl Into<String>) -> SpError {
    SpError::with_detail(ErrorCode::Unsupported, detail)
}

/// El lugar (desde 1) de cada entrada en la lista que ve el usuario: `options.positions`, que la
/// interfaz envía cuando no manda todos sus archivos, o el orden de las entradas.
///
/// # Errors
/// `Unsupported` si `positions` no es una lista de enteros positivos, uno por entrada.
pub fn list_positions(options: &Value, inputs: usize) -> SpResult<Vec<usize>> {
    match options.get("positions") {
        None | Some(Value::Null) => Ok((1..=inputs).collect()),
        Some(list) => serde_json::from_value::<Vec<usize>>(list.clone())
            .ok()
            .filter(|p| p.len() == inputs && !p.contains(&0))
            .ok_or_else(|| unsupported("positions no coincide con las entradas")),
    }
}

/// El error de validar la entrada que está en el lugar `position` de la lista, dicho para el
/// usuario y sin su ruta.
pub(crate) fn input_error(position: usize, path: &Path, error: SpError) -> SpError {
    // La forma de la ruta se mira antes de tocar el disco: una de red sería una petición de red.
    if !crate::commands::is_local_disk_path(path) {
        return SpError::with_user_detail(
            error.code,
            format!("El archivo {position} de la lista no está en un disco local de este equipo."),
        );
    }
    if matches!(path.try_exists(), Ok(false)) {
        return SpError::with_user_detail(
            ErrorCode::Io,
            format!("No se encuentra el archivo {position} de la lista."),
        );
    }
    SpError::with_user_detail(
        error.code,
        format!("El archivo {position} de la lista no se puede usar: tiene que ser un PDF."),
    )
}

/// Separa `options` en la operación y las contraseñas (una `Option` por entrada).
///
/// # Errors
/// `Unsupported` si `options` no es un objeto, la operación no se conoce o no es válida, o
/// `passwords` no es una lista de textos o nulos de la misma longitud que `inputs`.
/// Los errores nunca incluyen contraseñas.
pub fn parse_options(options: &Value, inputs: usize) -> SpResult<(Operation, Vec<Option<String>>)> {
    let Value::Object(map) = options else {
        return Err(unsupported("options debe ser un objeto"));
    };
    let mut op_map: Map<String, Value> = map.clone();
    // Opciones de otras herramientas que el frontend puede arrastrar en un reintento.
    op_map.remove("engine_mode");
    op_map.remove("inputs");
    // La lee `list_positions`.
    op_map.remove("positions");
    let passwords = match op_map.remove("passwords") {
        None | Some(Value::Null) => vec![None; inputs],
        Some(Value::Array(list)) => list
            .into_iter()
            .map(|v| match v {
                Value::Null => Ok(None),
                Value::String(s) if s.is_empty() => Ok(None),
                Value::String(s) => Ok(Some(s)),
                _ => Err(unsupported("passwords: se esperaba texto o nulo")),
            })
            .collect::<SpResult<Vec<_>>>()?,
        Some(_) => return Err(unsupported("passwords debe ser una lista")),
    };
    if passwords.len() != inputs {
        return Err(unsupported("passwords no coincide con las entradas"));
    }
    // El detalle de serde no incluye valores de campos ajenos a `Operation`, y las contraseñas
    // ya no están en el mapa.
    let op: Operation = serde_json::from_value(Value::Object(op_map))
        .map_err(|e| unsupported(format!("operación no válida: {e}")))?;
    Ok((op, passwords))
}

/// Ejecuta tareas `organize` con el `qpdf.exe` del paquete.
pub struct OrganizeRunner {
    qpdf: SpResult<Qpdf>,
}

impl OrganizeRunner {
    /// `dir` es la carpeta con `qpdf.exe`. Si falta, el ejecutor se crea igual y cada tarea
    /// falla con `EngineUnavailable` (la app arranca).
    pub fn new(dir: &Path) -> Self {
        Self {
            qpdf: Qpdf::locate(dir),
        }
    }

    /// `true` si `qpdf.exe` está.
    pub fn available(&self) -> bool {
        self.qpdf.is_ok()
    }
}

impl JobRunner for OrganizeRunner {
    fn run(&self, spec: &JobSpec, ctx: &JobCtx) -> SpResult<JobOutcome> {
        let qpdf = self.qpdf.as_ref().map_err(Clone::clone)?;
        let (op, passwords) = parse_options(&spec.options, spec.inputs.len())?;
        let positions = list_positions(&spec.options, spec.inputs.len())?;
        let inputs: Vec<Input> = spec
            .inputs
            .iter()
            .zip(passwords)
            .zip(positions)
            .map(|((path, password), position)| Input {
                path: path.clone(),
                password,
                position: Some(position),
            })
            .collect();
        sp_organize::run(qpdf, &op, &inputs, &spec.output, ctx)
    }
}

/// Enruta por `spec.tool`: `organize` al ejecutor de páginas, `docops` al de operaciones sobre
/// un documento y el resto a las conversiones.
pub struct RoutingRunner {
    convert: Arc<dyn JobRunner>,
    organize: Arc<dyn JobRunner>,
    docops: Arc<dyn JobRunner>,
}

impl RoutingRunner {
    pub fn new(
        convert: Arc<dyn JobRunner>,
        organize: Arc<dyn JobRunner>,
        docops: Arc<dyn JobRunner>,
    ) -> Self {
        Self {
            convert,
            organize,
            docops,
        }
    }
}

impl JobRunner for RoutingRunner {
    fn run(&self, spec: &JobSpec, ctx: &JobCtx) -> SpResult<JobOutcome> {
        if spec.tool == TOOL {
            self.organize.run(spec, ctx)
        } else if spec.tool == crate::docops::TOOL {
            self.docops.run(spec, ctx)
        } else {
            self.convert.run(spec, ctx)
        }
    }
}
