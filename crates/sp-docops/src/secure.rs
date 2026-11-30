//! Proteger y desbloquear.

use std::path::Path;

use sp_core::{ErrorCode, SpError, SpResult};
use sp_organize::path_text;

use crate::deliver::Expected;
use crate::inspect::Facts;
use crate::job::{Job, password_arg};

/// Lo que admite AES-256: qpdf recortaría en silencio lo que pase.
const MAX_PASSWORD_BYTES: usize = 127;

/// La contraseña nueva: de 1 a 127 bytes, sin caracteres de control (un salto de línea, un NUL o
/// un ^Z partirían lo que se le escribe a qpdf).
pub(crate) fn check_new_password(password: &str) -> SpResult<()> {
    let refuse = |why: &str| Err(SpError::with_user_detail(ErrorCode::Unsupported, why));
    if password.is_empty() {
        refuse("Escribe una contraseña.")
    } else if password.len() > MAX_PASSWORD_BYTES {
        refuse("La contraseña es demasiado larga: admite hasta 127 bytes.")
    } else if password.chars().any(char::is_control) {
        refuse("La contraseña no puede llevar saltos de línea, tabuladores ni otros controles.")
    } else {
        Ok(())
    }
}

/// La contraseña de la entrada: vacía es como ninguna. Con caracteres de control no se le puede
/// pasar a qpdf entera, así que se da por mala.
pub(crate) fn given_password(password: Option<&str>) -> SpResult<Option<&str>> {
    match password {
        Some(p) if p.chars().any(char::is_control) => Err(SpError::new(ErrorCode::Password)),
        other => Ok(other.filter(|p| !p.is_empty())),
    }
}

/// Quitar lo que protege un documento cifrado pide una contraseña suya, y la de propietario si
/// abre sin ninguna (así no se saltan las restricciones de quien no la sabe).
fn authorize(facts: &Facts, given: Option<&str>) -> SpResult<()> {
    if !facts.encrypted {
        return Ok(());
    }
    if facts.opens_without_password && !facts.owner_password {
        return Err(SpError::with_user_detail(
            ErrorCode::Password,
            "Para quitar las restricciones hace falta la contraseña de propietario.",
        ));
    }
    // Si no abre sin contraseña, `inspect` ya comprobó la dada.
    given
        .map(|_| ())
        .ok_or_else(|| SpError::new(ErrorCode::Password))
}

pub(crate) fn protect(
    job: &mut Job<'_>,
    input: &str,
    facts: &Facts,
    given: Option<&str>,
    new_password: &str,
    out: &Path,
) -> SpResult<Expected> {
    authorize(facts, given)?;
    let mut args: Vec<String> = password_arg(facts.opening_password(given))
        .into_iter()
        .collect();
    args.extend([
        "--encrypt".to_owned(),
        format!("--user-password={new_password}"),
        format!("--owner-password={new_password}"),
        "--bits=256".to_owned(),
        "--".to_owned(),
        input.to_owned(),
        path_text(out)?.to_owned(),
    ]);
    job.qpdf(&args)?;
    Ok(Expected {
        password: Some(new_password.to_owned()),
        encrypted: true,
        needs_password: true,
        same_as: None,
    })
}

pub(crate) fn unlock(
    job: &mut Job<'_>,
    input: &str,
    facts: &Facts,
    given: Option<&str>,
    out: &Path,
) -> SpResult<Expected> {
    if !facts.encrypted {
        return Err(SpError::with_user_detail(
            ErrorCode::Unsupported,
            "Este PDF no está protegido.",
        ));
    }
    authorize(facts, given)?;
    let mut args: Vec<String> = password_arg(facts.opening_password(given))
        .into_iter()
        .collect();
    args.extend(["--decrypt", input, path_text(out)?].map(str::to_owned));
    job.qpdf(&args)?;
    Ok(Expected {
        password: None,
        encrypted: false,
        needs_password: false,
        same_as: None,
    })
}
