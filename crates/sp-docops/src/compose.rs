//! Varias operaciones en una sola copia: primero las páginas (quitar, duplicar, reordenar, añadir
//! en blanco) y después los pasos, cada uno sobre el resultado del anterior. Los intermedios viven
//! en una carpeta temporal; solo se entrega el último.

use std::fs::File;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sp_core::{ErrorCode, JobCtx, JobOutcome, OutputTarget, SpError, SpResult, TempWorkspace};
use sp_organize::{Input, ItemSpec, Operation, Qpdf};

use crate::{DocOp, ENGINE, Request};

/// Pasos que se encadenan, como mucho.
const MAX_STEPS: usize = 16;
const SUFFIX: &str = "-editado";

/// Lo que se guarda de una vez. En JSON: `{ "op": "compose", "pages": […], "steps": […] }`.
#[derive(Debug, Clone, Deserialize)]
pub struct Compose {
    /// Las páginas de la copia, en orden: `{ "source": 0, "page": n }` o `{ "blank": [w, h] }`.
    /// `None` = las del original, tal cual.
    #[serde(default)]
    pub pages: Option<Vec<ItemSpec>>,
    /// Lo que se aplica después, en este orden. Las páginas que nombran son las de la copia.
    #[serde(default)]
    pub steps: Vec<Step>,
}

/// Un paso: una operación y las imágenes que usa.
#[derive(Debug, Clone, Deserialize)]
pub struct Step {
    #[serde(flatten)]
    pub op: DocOp,
    /// Índices en [`Request::images`]; el paso las ve en este orden (la marca de agua, la
    /// primera; Editar, la que diga cada elemento).
    #[serde(default)]
    pub images: Vec<u32>,
}

fn refuse(why: &str) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, why)
}

/// Las imágenes de un paso.
fn pick<'a>(wanted: &[u32], images: &[&'a Path]) -> SpResult<Vec<&'a Path>> {
    wanted
        .iter()
        .map(|&index| {
            usize::try_from(index)
                .ok()
                .and_then(|i| images.get(i).copied())
                .ok_or_else(|| refuse("Falta una de las imágenes."))
        })
        .collect()
}

/// Añade los avisos de un paso sin repetir los que ya dio otro.
fn merge(all: &mut Vec<String>, new: Vec<String>) {
    for notice in new {
        if !all.contains(&notice) {
            all.push(notice);
        }
    }
}

/// Lo que se puede rechazar sin abrir nada.
pub(crate) fn check(plan: &Compose) -> SpResult<()> {
    if plan.pages.is_none() && plan.steps.is_empty() {
        return Err(refuse("No hay nada que guardar."));
    }
    if plan.pages.as_ref().is_some_and(Vec::is_empty) {
        return Err(refuse(
            "El documento tiene que conservar al menos una página.",
        ));
    }
    if plan.steps.len() > MAX_STEPS {
        return Err(refuse(
            "Hay demasiados cambios distintos para una sola copia.",
        ));
    }
    let last = plan.steps.len().saturating_sub(1);
    for (i, step) in plan.steps.iter().enumerate() {
        // La compresión y la redacción solo pueden cerrar una copia, nunca combinarse.
        let closes = i == last
            && matches!(
                step.op,
                DocOp::ApplyRedactions { .. } | DocOp::Compress { .. }
            );
        if !closes
            && !matches!(
                step.op,
                DocOp::Edit { .. }
                    | DocOp::EditText { .. }
                    | DocOp::Watermark(_)
                    | DocOp::PageNumbers(_)
                    | DocOp::Annotate { .. }
            )
        {
            return Err(refuse(
                "Uno de los cambios no se puede guardar junto a los demás.",
            ));
        }
    }
    Ok(())
}

/// Aplica `plan` a `req.input` y entrega **un** PDF nuevo (`…-editado.pdf`). Cada paso se
/// comprueba como si fuera solo; si uno falla, o se cancela, no queda ningún archivo nuevo.
///
/// # Errors
/// `Unsupported` si no hay nada que hacer, un paso no se puede encadenar o falta una imagen; los
/// de cada paso ([`run`](crate::run), [`sp_organize::run`]).
pub(crate) fn compose(
    qpdf: &Qpdf,
    plan: &Compose,
    req: &Request<'_>,
    output: &OutputTarget,
    ctx: &JobCtx,
) -> SpResult<JobOutcome> {
    check(plan)?;
    // Antes de tocar nada: que cada paso tenga sus imágenes.
    let images = plan
        .steps
        .iter()
        .map(|step| pick(&step.images, req.images))
        .collect::<SpResult<Vec<_>>>()?;

    let work = TempWorkspace::new("sp-compose")?;
    let stages = plan.steps.len() + usize::from(plan.pages.is_some());
    // El último tramo es la entrega.
    let span = 0.95 / stages as f32;
    let mut done = 0_usize;
    let mut next = |ctx: &JobCtx| -> SpResult<(JobCtx, OutputTarget)> {
        let folder = work.path().join(done.to_string());
        std::fs::create_dir(&folder)?;
        let from = span * done as f32;
        done += 1;
        Ok((ctx.slice(from, from + span), OutputTarget::Folder(folder)))
    };

    let mut current: PathBuf = req.input.to_path_buf();
    let mut notices = Vec::new();
    let take = |outcome: JobOutcome, notices: &mut Vec<String>| -> SpResult<PathBuf> {
        let path = outcome
            .outputs
            .into_iter()
            .next()
            .ok_or_else(|| SpError::new(ErrorCode::InvalidOutput))?;
        merge(notices, outcome.notices);
        Ok(path)
    };

    if let Some(items) = &plan.pages {
        ctx.check()?;
        let (part, folder) = next(ctx)?;
        let input = Input {
            path: current.clone(),
            password: req.password.filter(|p| !p.is_empty()).map(str::to_owned),
            position: None,
        };
        let op = Operation::Organize {
            items: items.clone(),
        };
        let outcome = sp_organize::run(qpdf, &op, &[input], &folder, &part)?;
        current = take(outcome, &mut notices)?;
    }
    for (step, images) in plan.steps.iter().zip(&images) {
        ctx.check()?;
        let (part, folder) = next(ctx)?;
        let request = Request {
            input: &current,
            images,
            ..*req
        };
        let outcome = crate::run(qpdf, &step.op, &request, &folder, &part)?;
        current = take(outcome, &mut notices)?;
    }

    ctx.progress(0.95, "guardando");
    let path = sp_organize::deliver(File::open(&current)?, req.input, SUFFIX, "pdf", output, ctx)?;
    ctx.progress(1.0, "listo");
    Ok(JobOutcome {
        outputs: vec![path],
        engine: Some(ENGINE.to_owned()),
        engines: vec![ENGINE.to_owned()],
        notices,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn picks_each_step_its_images_in_order() {
        let (a, b) = (Path::new("a.png"), Path::new("b.png"));
        assert_eq!(pick(&[1, 0, 1], &[a, b]).unwrap(), [b, a, b]);
        assert!(pick(&[], &[a]).unwrap().is_empty());
        assert_eq!(
            pick(&[2], &[a, b]).unwrap_err().code,
            ErrorCode::Unsupported
        );
    }

    #[test]
    fn notices_are_not_repeated() {
        let mut all = vec!["uno".to_owned()];
        merge(&mut all, vec!["dos".to_owned(), "uno".to_owned()]);
        merge(&mut all, vec!["dos".to_owned()]);
        assert_eq!(all, ["uno", "dos"]);
    }

    #[test]
    fn applying_the_redaction_can_only_close_the_chain() {
        let plan = |steps: &str| -> Compose {
            serde_json::from_str(&format!(r#"{{"steps":[{steps}]}}"#)).unwrap()
        };
        let apply =
            r#"{"op":"apply_redactions","areas":[{"page":1,"at":{"x":1,"y":2,"w":3,"h":4}}]}"#;
        let edit = r#"{"op":"edit","items":[]}"#;
        assert!(check(&plan(&format!("{edit},{apply}"))).is_ok());
        assert!(check(&plan(apply)).is_ok());
        assert_eq!(
            check(&plan(&format!("{apply},{edit}"))).unwrap_err().code,
            ErrorCode::Unsupported
        );
        // Redactar a secas (sin las marcas del PDF) no se encadena.
        let redact = r#"{"op":"redact","areas":[{"page":1,"at":{"x":1,"y":2,"w":3,"h":4}}]}"#;
        assert!(check(&plan(redact)).is_err());
    }

    #[test]
    fn compression_can_only_finish_a_copy() {
        let compression = serde_json::json!({"op":"compress","level":"normal"});
        let edit = serde_json::json!({"op":"edit","items":[]});
        let plan =
            |steps| serde_json::from_value::<Compose>(serde_json::json!({"steps": steps})).unwrap();
        assert!(check(&plan(vec![edit.clone(), compression.clone()])).is_ok());
        assert!(check(&plan(vec![compression.clone(), edit])).is_err());
        assert!(check(&plan(vec![compression.clone(), compression])).is_err());
    }

    #[test]
    fn reads_steps_with_their_images() {
        let plan: Compose = serde_json::from_str(
            r#"{"pages":[{"source":0,"page":2},{"blank":[10,20]}],
                "steps":[{"op":"edit","items":[],"images":[1,0]},{"op":"flatten"}]}"#,
        )
        .unwrap();
        assert_eq!(plan.pages.as_ref().unwrap().len(), 2);
        assert!(matches!(plan.steps[0].op, DocOp::Edit { .. }));
        assert_eq!(plan.steps[0].images, [1, 0]);
        assert!(plan.steps[1].images.is_empty());
        // Aplanar no se encadena.
        assert_eq!(check(&plan).unwrap_err().code, ErrorCode::Unsupported);
    }
}
