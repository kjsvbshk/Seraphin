//! Lo que hay que saber de un PDF antes de tocarlo.

use std::path::Path;

use serde::Deserialize;
use serde_json::Value;
use sp_core::{ErrorCode, JobCtx, SpError, SpResult, TempWorkspace};
use sp_organize::{AcroForm, Qpdf, path_text};

use crate::job::{Job, password_arg, unreadable};

#[derive(Debug)]
pub(crate) struct Facts {
    pub pages: u32,
    pub encrypted: bool,
    pub opens_without_password: bool,
    /// La contraseña dada es la de propietario.
    pub owner_password: bool,
    /// Tiene una firma digital.
    pub signed: bool,
    /// No se ha podido saber si la tiene.
    pub signature_unknown: bool,
    /// El cifrado del documento.
    pub protection: Encryption,
    /// Tiene campos de formulario (o no se ha podido saber).
    pub forms: bool,
    /// qpdf tuvo que reparar o ignorar algo al leerlo.
    pub warned: bool,
    /// La parte de PDF/A que dice cumplir (`pdfaid:part` del XMP), si dice alguna.
    pub pdfa: Option<String>,
}

impl Facts {
    /// La contraseña con la que leer el documento: la dada, si hace falta o es la de propietario.
    pub fn opening_password<'a>(&self, given: Option<&'a str>) -> Option<&'a str> {
        given.filter(|_| !self.opens_without_password || self.owner_password)
    }
}

/// La clave `encrypt` de `qpdf --json`. Solo lo que hace falta: el resto puede traer en claro la
/// contraseña de usuario.
#[derive(Deserialize)]
struct Report {
    encrypt: Encryption,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Encryption {
    pub encrypted: bool,
    #[serde(rename = "ownerpasswordmatched")]
    pub owner_matched: bool,
    /// Algoritmo, revisión y bits de permisos (la clave no se pide: va `null`).
    parameters: Value,
    /// Qué se permite.
    capabilities: Value,
}

impl Encryption {
    /// El mismo cifrado con los mismos permisos.
    pub fn same_protection(&self, other: &Self) -> bool {
        self.encrypted == other.encrypted
            && self.parameters == other.parameters
            && self.capabilities == other.capabilities
    }
}

/// El cifrado de `path` abriéndolo con `password`. Va por la salida estándar: no toca el disco.
pub(crate) fn encryption(
    qpdf: &Qpdf,
    path: &str,
    password: Option<&str>,
    ctx: &JobCtx,
) -> SpResult<Encryption> {
    let mut args: Vec<String> = password_arg(password).into_iter().collect();
    args.extend(["--json=2", "--json-key=encrypt", path].map(str::to_owned));
    let run = qpdf.run(&args, ctx)?;
    serde_json::from_str::<Report>(&run.stdout)
        .map(|r| r.encrypt)
        .map_err(|_| unreadable())
}

/// Páginas de `path`, y si qpdf avisó de algo.
pub(crate) fn page_count(
    qpdf: &Qpdf,
    path: &str,
    password: Option<&str>,
    ctx: &JobCtx,
) -> SpResult<(u32, bool)> {
    let mut args: Vec<String> = password_arg(password).into_iter().collect();
    args.extend(["--show-npages", path].map(str::to_owned));
    let run = qpdf.run(&args, ctx)?;
    let pages = run.stdout.trim().parse().map_err(|_| {
        SpError::with_detail(ErrorCode::EngineFailed, "qpdf no dio el número de páginas")
    })?;
    Ok((pages, run.warnings))
}

/// `true` si `path` se abre sin contraseña.
pub(crate) fn opens_without_password(qpdf: &Qpdf, path: &str, ctx: &JobCtx) -> SpResult<bool> {
    match page_count(qpdf, path, None, ctx) {
        Ok(_) => Ok(true),
        Err(e) if e.code == ErrorCode::Password => Ok(false),
        Err(e) => Err(e),
    }
}

/// `path` debe ser absoluta.
///
/// Si el documento abre sin contraseña, una `password` que no vale no es un error aquí: queda
/// `owner_password: false` y quien necesite la de propietario decide.
///
/// # Errors
/// `Password` si el documento la pide y falta o no vale; los de [`Qpdf::run`].
pub(crate) fn inspect(
    qpdf: &Qpdf,
    path: &Path,
    password: Option<&str>,
    ctx: &JobCtx,
) -> SpResult<Facts> {
    let path = path_text(path)?;
    let opens = opens_without_password(qpdf, path, ctx)?;
    if !opens && password.is_none() {
        return Err(SpError::new(ErrorCode::Password));
    }
    let (encryption, owner_password) = match encryption(qpdf, path, password, ctx) {
        Ok(found) => {
            // Sin contraseña dada, que la de propietario esté vacía no cuenta.
            let owner = password.is_some() && found.owner_matched;
            (found, owner)
        }
        Err(e) if opens && e.code == ErrorCode::Password => {
            (encryption(qpdf, path, None, ctx)?, false)
        }
        Err(e) => return Err(e),
    };
    let mut facts = Facts {
        pages: 0,
        encrypted: encryption.encrypted,
        opens_without_password: opens,
        owner_password,
        signed: false,
        signature_unknown: false,
        protection: encryption,
        forms: false,
        warned: false,
        pdfa: None,
    };
    let password = facts.opening_password(password);
    (facts.pages, facts.warned) = page_count(qpdf, path, password, ctx)?;

    #[derive(Deserialize)]
    struct Forms {
        acroform: AcroForm,
    }
    let mut job = Job {
        qpdf,
        ctx,
        work: TempWorkspace::new("sp-docops")?,
        warned: facts.warned,
    };
    match job.json::<Forms>(path, password, &["--json-key=acroform"])? {
        Some(report) => {
            facts.signed = report.acroform.is_signed();
            facts.forms = report.acroform.has_fields();
        }
        // Los campos se dan por presentes; de la firma se avisa en condicional.
        None => {
            facts.forms = true;
            facts.signature_unknown = true;
        }
    }
    facts.pdfa = sp_organize::pdfa_part(qpdf, path, password, job.work.path(), ctx)?;
    facts.warned = job.warned;
    Ok(facts)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn same_protection_compares_permissions_too() {
        let read = |p: i64, print: bool| {
            serde_json::from_value::<Encryption>(json!({
                "encrypted": true, "ownerpasswordmatched": false,
                "parameters": { "P": p, "R": 6 }, "capabilities": { "printhigh": print },
            }))
            .unwrap()
        };

        assert!(read(-4, true).same_protection(&read(-4, true)));
        assert!(!read(-4, true).same_protection(&read(-2072, true)));
        assert!(!read(-4, true).same_protection(&read(-4, false)));
    }
}
