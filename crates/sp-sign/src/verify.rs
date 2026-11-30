//! Comprobar una firma desacoplada ya hecha, y la hora con que se firma.

use std::time::{SystemTime, UNIX_EPOCH};

use sp_core::{ErrorCode, SpError, SpResult};
use windows::Win32::Security::Cryptography::{
    CERT_CONTEXT, CRYPT_VERIFY_MESSAGE_PARA, CertFreeCertificateContext,
    CryptVerifyDetachedMessageSignature, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

/// Libera el certificado firmante que devuelve la verificación.
struct CertGuard(*mut CERT_CONTEXT);

impl Drop for CertGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: contexto devuelto por CryptVerifyDetachedMessageSignature, liberado una vez.
            let _ = unsafe { CertFreeCertificateContext(Some(self.0)) };
        }
    }
}

/// Verifica el CMS desacoplado `cms` sobre la concatenación de `parts` (los dos tramos del
/// `/ByteRange`) con `CryptVerifyDetachedMessageSignature`: el resumen y la firma, no la
/// confianza en el certificado. Devuelve el DER del certificado firmante.
///
/// # Errors
/// [`ErrorCode::InvalidOutput`] si no verifica (solo con el código de Windows) o algo no cabe
/// en los tamaños de la API.
pub fn verify_detached(cms: &[u8], parts: &[&[u8]]) -> SpResult<Vec<u8>> {
    let too_big = || SpError::with_detail(ErrorCode::InvalidOutput, "firma demasiado grande");
    let para = CRYPT_VERIFY_MESSAGE_PARA {
        cbSize: u32::try_from(std::mem::size_of::<CRYPT_VERIFY_MESSAGE_PARA>())
            .map_err(|_| too_big())?,
        dwMsgAndCertEncodingType: X509_ASN_ENCODING.0 | PKCS_7_ASN_ENCODING.0,
        ..Default::default()
    };
    let pointers: Vec<*const u8> = parts.iter().map(|p| p.as_ptr()).collect();
    let lengths = parts
        .iter()
        .map(|p| u32::try_from(p.len()))
        .collect::<Result<Vec<u32>, _>>()
        .map_err(|_| too_big())?;
    let count = u32::try_from(parts.len()).map_err(|_| too_big())?;
    if u32::try_from(cms.len()).is_err() {
        return Err(too_big());
    }
    let mut signer: *mut CERT_CONTEXT = std::ptr::null_mut();
    // SAFETY: punteros y longitudes válidos mientras dura la llamada; `signer` lo libera el
    // guardián.
    let result = unsafe {
        CryptVerifyDetachedMessageSignature(
            &raw const para,
            0,
            cms,
            count,
            pointers.as_ptr(),
            lengths.as_ptr(),
            Some(&raw mut signer),
        )
    };
    let guard = CertGuard(signer);
    result.map_err(|e| {
        SpError::with_detail(
            ErrorCode::InvalidOutput,
            format!("la firma no verifica: {:#010x}", e.code().0),
        )
    })?;
    if guard.0.is_null() {
        return Err(SpError::with_detail(
            ErrorCode::InvalidOutput,
            "la firma no dice su certificado",
        ));
    }
    // SAFETY: contexto válido devuelto por la API; se copia antes de liberarlo.
    let der = unsafe {
        let cert = &*guard.0;
        let len = usize::try_from(cert.cbCertEncoded).map_err(|_| too_big())?;
        std::slice::from_raw_parts(cert.pbCertEncoded, len).to_vec()
    };
    Ok(der)
}

/// Ahora: segundos desde 1970 (UTC) y desfase de la hora local respecto a UTC, en minutos
/// (con el horario de verano si está en vigor). Sin zona horaria conocida, desfase 0.
#[must_use]
pub fn signing_time() -> (u64, i16) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: `zone` es una estructura válida que la API rellena.
    let kind = unsafe { GetTimeZoneInformation(&raw mut zone) };
    // 0 = sin horario de verano, 1 = estándar, 2 = verano; u32::MAX = error.
    let bias = match kind {
        0 => Some(zone.Bias),
        1 => Some(zone.Bias + zone.StandardBias),
        2 => Some(zone.Bias + zone.DaylightBias),
        _ => None,
    };
    let offset = bias
        .and_then(|b| i16::try_from(-b).ok())
        .filter(|o| o.unsigned_abs() <= 14 * 60)
        .unwrap_or(0);
    (secs, offset)
}
