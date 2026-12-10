//! Comprobar una firma desacoplada ya hecha, y la hora con que se firma (macOS).

use std::time::{SystemTime, UNIX_EPOCH};

use rsa::pkcs8::DecodePublicKey;
use rsa::signature::hazmat::PrehashVerifier;
use sha2::Sha256;
use sp_core::{ErrorCode, SpError, SpResult};

use crate::cert::CertView;
use crate::cms::{self, OID_EC_PUBLIC_KEY, OID_P256, OID_P384, OID_RSA};
use crate::der::{self, OCTET_STRING, SET, Tlv, children, ctx};
use crate::hash::sha256;

const OID_SIGNED_DATA: &[u64] = &[1, 2, 840, 113_549, 1, 7, 2];
const OID_SHA256: &[u64] = &[2, 16, 840, 1, 101, 3, 4, 2, 1];
const OID_MESSAGE_DIGEST: &[u64] = &[1, 2, 840, 113_549, 1, 9, 4];

fn bad(msg: &str) -> SpError {
    SpError::with_detail(
        ErrorCode::InvalidOutput,
        format!("la firma no verifica: {msg}"),
    )
}

/// Hijos de un elemento construido.
fn kids<'a>(t: &Tlv<'a>) -> SpResult<Vec<Tlv<'a>>> {
    children(t.content).ok_or_else(|| bad("CMS mal formado"))
}

/// Verifica el CMS desacoplado `cms_der` sobre la concatenación de `parts` (los dos tramos del
/// `/ByteRange`): el resumen y la firma, no la confianza en el certificado. Devuelve el DER del
/// certificado firmante.
///
/// # Errors
/// [`ErrorCode::InvalidOutput`] si no verifica.
pub fn verify_detached(cms_der: &[u8], parts: &[&[u8]]) -> SpResult<Vec<u8>> {
    let (info, _) = der::read(cms_der).ok_or_else(|| bad("CMS mal formado"))?;
    let info = kids(&info)?;
    let [oid, content] = info.as_slice() else {
        return Err(bad("CMS mal formado"));
    };
    if oid.raw != der::oid(OID_SIGNED_DATA).as_slice() {
        return Err(bad("no es SignedData"));
    }
    let (signed_data, _) = der::read(content.content).ok_or_else(|| bad("CMS mal formado"))?;
    let sd = kids(&signed_data)?;
    // version, digestAlgorithms, encapContentInfo, [0] certificates, signerInfos.
    let certs_tlv = sd
        .iter()
        .find(|t| t.tag == ctx(0))
        .ok_or_else(|| bad("sin certificados"))?;
    let signer_infos = sd
        .last()
        .filter(|t| t.tag == SET)
        .ok_or_else(|| bad("sin firmante"))?;
    let signer_infos = kids(signer_infos)?;
    let [signer_info] = signer_infos.as_slice() else {
        return Err(bad("se esperaba un único firmante"));
    };
    let si = kids(signer_info)?;
    // version, sid, digestAlgorithm, [0] signedAttrs, signatureAlgorithm, signature.
    let [_, sid, dig_alg, attrs, _, signature] = si.as_slice() else {
        return Err(bad("firmante mal formado"));
    };
    if attrs.tag != ctx(0) || signature.tag != OCTET_STRING {
        return Err(bad("firmante mal formado"));
    }
    let dig_alg = kids(dig_alg)?;
    if dig_alg.first().map(|t| t.raw) != Some(der::oid(OID_SHA256).as_slice()) {
        return Err(bad("resumen no soportado"));
    }

    // El atributo messageDigest debe ser el SHA-256 del contenido.
    let expected = sha256(parts)?;
    let md_oid = der::oid(OID_MESSAGE_DIGEST);
    let mut digest_ok = false;
    for attr in kids(attrs)? {
        let a = kids(&attr)?;
        if a.first().map(|t| t.raw) == Some(md_oid.as_slice()) {
            let set = a.get(1).ok_or_else(|| bad("atributo mal formado"))?;
            let (val, _) = der::read(set.content).ok_or_else(|| bad("atributo mal formado"))?;
            digest_ok = val.tag == OCTET_STRING && val.content == expected.as_slice();
        }
    }
    if !digest_ok {
        return Err(bad("el resumen no coincide"));
    }

    // Certificado firmante: el que coincide con issuerAndSerialNumber.
    let sid_parts = kids(sid)?;
    let [issuer, serial] = sid_parts.as_slice() else {
        return Err(bad("firmante mal formado"));
    };
    let mut signer_cert: Option<&[u8]> = None;
    for c in kids(certs_tlv)? {
        if CertView::parse(c.raw).is_ok_and(|v| v.issuer == issuer.raw && v.serial == serial.raw) {
            signer_cert = Some(c.raw);
            break;
        }
    }
    let cert_der = signer_cert.ok_or_else(|| bad("falta el certificado firmante"))?;

    // La firma cubre los atributos con etiqueta SET (RFC 5652 §5.4).
    let mut signed = attrs.raw.to_vec();
    signed[0] = SET;
    let prehash = sha256(&[&signed])?;
    verify_signature(cert_der, &prehash, signature.content)?;
    Ok(cert_der.to_vec())
}

/// Comprueba `signature` sobre `prehash` con la clave pública del certificado.
fn verify_signature(cert_der: &[u8], prehash: &[u8; 32], signature: &[u8]) -> SpResult<()> {
    let view = CertView::parse(cert_der)?;
    let spki_der = view.spki.raw;
    let (alg, param) = cms::spki_algorithm(&view.spki).ok_or_else(|| bad("clave ilegible"))?;
    let ok = if alg == der::oid(OID_RSA).as_slice() {
        let key = rsa::PublicKey::from_public_key_der(spki_der).map_err(|_| bad("clave RSA"))?;
        let sig = rsa::pkcs1v15::Signature::try_from(signature).map_err(|_| bad("firma RSA"))?;
        rsa::pkcs1v15::VerifyingKey::<Sha256>::new(key)
            .verify_prehash(prehash, &sig)
            .is_ok()
    } else if alg == der::oid(OID_EC_PUBLIC_KEY).as_slice()
        && param == Some(der::oid(OID_P256).as_slice())
    {
        let key = p256::ecdsa::VerifyingKey::from_public_key_der(spki_der)
            .map_err(|_| bad("clave EC"))?;
        let sig = p256::ecdsa::Signature::from_der(signature).map_err(|_| bad("firma EC"))?;
        key.verify_prehash(prehash, &sig).is_ok()
    } else if alg == der::oid(OID_EC_PUBLIC_KEY).as_slice()
        && param == Some(der::oid(OID_P384).as_slice())
    {
        let key = p384::ecdsa::VerifyingKey::from_public_key_der(spki_der)
            .map_err(|_| bad("clave EC"))?;
        let sig = p384::ecdsa::Signature::from_der(signature).map_err(|_| bad("firma EC"))?;
        key.verify_prehash(prehash, &sig).is_ok()
    } else {
        return Err(bad("algoritmo no soportado"));
    };
    if ok {
        Ok(())
    } else {
        Err(bad("firma no válida"))
    }
}

/// Ahora: segundos desde 1970 (UTC) y desfase de la hora local respecto a UTC, en minutos
/// (con el horario de verano si está en vigor). Sin zona horaria conocida, desfase 0.
#[must_use]
pub fn signing_time() -> (u64, i16) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let offset = i64::try_from(secs)
        .ok()
        .and_then(|s| libc::time_t::try_from(s).ok())
        .and_then(local_offset_minutes)
        .and_then(|m| i16::try_from(m).ok())
        .filter(|o| o.unsigned_abs() <= 14 * 60)
        .unwrap_or(0);
    (secs, offset)
}

/// Desfase local en minutos para el instante `t` (`localtime_r`, `tm_gmtoff`).
fn local_offset_minutes(t: libc::time_t) -> Option<i64> {
    // SAFETY: `tm` es una estructura de C de ceros válida; `localtime_r` la rellena y solo lee `t`.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&raw const t, &raw mut tm).is_null() {
            return None;
        }
        tm
    };
    Some(tm.tm_gmtoff / 60) // `tm_gmtoff` ya es `i64` en macOS
}
