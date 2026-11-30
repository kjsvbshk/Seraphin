//! Lectura de los campos X.509 que usa la firma, elección del certificado firmante y cadena.

use sp_core::{ErrorCode, SpError, SpResult};

use crate::der::{
    self, BIT_STRING, BOOLEAN, INTEGER, OCTET_STRING, OID, SEQUENCE, Tlv, children, ctx,
};

const OID_KEY_USAGE: &[u64] = &[2, 5, 29, 15];
const OID_BASIC_CONSTRAINTS: &[u64] = &[2, 5, 29, 19];
const OID_SUBJECT_KEY_ID: &[u64] = &[2, 5, 29, 14];
const OID_AUTHORITY_KEY_ID: &[u64] = &[2, 5, 29, 35];
const OID_EXT_KEY_USAGE: &[u64] = &[2, 5, 29, 37];

/// Usos extendidos (EKU) que valen para firmar documentos.
const DOCUMENT_EKUS: &[&[u64]] = &[
    &[1, 3, 6, 1, 5, 5, 7, 3, 36],       // id-kp-documentSigning (RFC 9336)
    &[1, 3, 6, 1, 5, 5, 7, 3, 4],        // id-kp-emailProtection
    &[2, 5, 29, 37, 0],                  // anyExtendedKeyUsage
    &[1, 2, 840, 113583, 1, 1, 5],       // Adobe Authentic Documents Trust
    &[1, 3, 6, 1, 4, 1, 311, 10, 3, 12], // Microsoft Document Signing
];

/// Bits de `KeyUsage` que permiten firmar: digitalSignature (0x80) o nonRepudiation (0x40).
const KU_SIGNING: u8 = 0xC0;

pub(crate) fn bad_cert() -> SpError {
    SpError::with_user_detail(
        ErrorCode::Unsupported,
        "No se pudo leer el certificado del archivo.",
    )
}

/// Campos del certificado X.509 que usa la firma (vistas sobre el DER).
pub(crate) struct CertView<'a> {
    /// `INTEGER` completo (etiqueta incluida).
    pub serial: &'a [u8],
    /// `Name` completo.
    pub issuer: &'a [u8],
    pub subject: &'a [u8],
    /// `SubjectPublicKeyInfo` (hijos: algoritmo, clave).
    pub spki: Tlv<'a>,
    /// Primer byte de bits de `KeyUsage`, si el certificado lleva la extensión.
    pub key_usage: Option<u8>,
    /// `basicConstraints` con `cA = TRUE`.
    pub is_ca: bool,
    /// `subjectKeyIdentifier`.
    pub ski: Option<&'a [u8]>,
    /// `keyIdentifier` de `authorityKeyIdentifier`.
    pub aki: Option<&'a [u8]>,
    /// OIDs (codificados) de `extKeyUsage`, si el certificado lleva la extensión.
    pub eku: Option<Vec<&'a [u8]>>,
}

/// Contenido de `extnValue` (el OCTET STRING que envuelve la extensión).
fn ext_value<'a>(parts: &[Tlv<'a>]) -> SpResult<Tlv<'a>> {
    let value = parts
        .iter()
        .skip(1)
        .find(|p| p.tag != BOOLEAN)
        .filter(|p| p.tag == OCTET_STRING)
        .ok_or_else(bad_cert)?;
    der::read(value.content)
        .map(|(t, _)| t)
        .ok_or_else(bad_cert)
}

impl<'a> CertView<'a> {
    pub(crate) fn parse(der: &'a [u8]) -> SpResult<Self> {
        let (cert, _) = der::read(der).ok_or_else(bad_cert)?;
        let top = children(cert.content).ok_or_else(bad_cert)?;
        let tbs = top.first().ok_or_else(bad_cert)?;
        let f = children(tbs.content).ok_or_else(bad_cert)?;
        let off = usize::from(f.first().is_some_and(|t| t.tag == ctx(0)));
        let get = |i: usize| f.get(off + i).copied().ok_or_else(bad_cert);
        let serial = get(0)?;
        let issuer = get(2)?;
        let subject = get(4)?;
        let spki = get(5)?;
        if serial.tag != INTEGER
            || issuer.tag != SEQUENCE
            || subject.tag != SEQUENCE
            || spki.tag != SEQUENCE
        {
            return Err(bad_cert());
        }
        let mut view = Self {
            serial: serial.raw,
            issuer: issuer.raw,
            subject: subject.raw,
            spki,
            key_usage: None,
            is_ca: false,
            ski: None,
            aki: None,
            eku: None,
        };
        let Some(ext) = f
            .get(off + 6..)
            .unwrap_or(&[])
            .iter()
            .find(|t| t.tag == ctx(3))
        else {
            return Ok(view);
        };
        let (exts, _) = der::read(ext.content).ok_or_else(bad_cert)?;
        let ku = der::oid(OID_KEY_USAGE);
        let bc = der::oid(OID_BASIC_CONSTRAINTS);
        let ski = der::oid(OID_SUBJECT_KEY_ID);
        let aki = der::oid(OID_AUTHORITY_KEY_ID);
        let eku = der::oid(OID_EXT_KEY_USAGE);
        for e in children(exts.content).ok_or_else(bad_cert)? {
            let parts = children(e.content).ok_or_else(bad_cert)?;
            let Some(id) = parts.first().map(|p| p.raw) else {
                return Err(bad_cert());
            };
            if id == ku.as_slice() {
                let bits = ext_value(&parts)?;
                if bits.tag != BIT_STRING {
                    return Err(bad_cert());
                }
                // content[0] = bits sin usar; content[1] = digitalSignature (0x80), ...
                view.key_usage = Some(bits.content.get(1).copied().unwrap_or(0));
            } else if id == bc.as_slice() {
                let seq = ext_value(&parts)?;
                let kids = children(seq.content).ok_or_else(bad_cert)?;
                view.is_ca = kids.first().is_some_and(|k| {
                    k.tag == BOOLEAN && k.content.first().is_some_and(|b| *b != 0)
                });
            } else if id == ski.as_slice() {
                let v = ext_value(&parts)?;
                if v.tag != OCTET_STRING {
                    return Err(bad_cert());
                }
                view.ski = Some(v.content);
            } else if id == aki.as_slice() {
                let seq = ext_value(&parts)?;
                // keyIdentifier [0] IMPLICIT OCTET STRING (primitivo: 0x80).
                view.aki = children(seq.content)
                    .ok_or_else(bad_cert)?
                    .iter()
                    .find(|k| k.tag == 0x80)
                    .map(|k| k.content);
            } else if id == eku.as_slice() {
                let seq = ext_value(&parts)?;
                let oids = children(seq.content).ok_or_else(bad_cert)?;
                view.eku = Some(
                    oids.iter()
                        .filter(|o| o.tag == OID)
                        .map(|o| o.raw)
                        .collect(),
                );
            }
        }
        Ok(view)
    }

    pub(crate) fn is_self_issued(&self) -> bool {
        self.issuer == self.subject
    }

    /// Su `KeyUsage` (si lo lleva) permite firmar.
    pub(crate) fn can_sign(&self) -> bool {
        self.key_usage.is_none_or(|ku| ku & KU_SIGNING != 0)
    }

    /// Sin EKU, o con alguno que valga para documentos.
    pub(crate) fn has_document_purpose(&self) -> bool {
        let Some(eku) = &self.eku else {
            return true;
        };
        DOCUMENT_EKUS
            .iter()
            .any(|arcs| eku.contains(&der::oid(arcs).as_slice()))
    }

    /// `issuer` emitió este certificado: el nombre coincide y, si ambos traen identificador de
    /// clave (AKI del hijo, SKI del emisor), también coinciden.
    pub(crate) fn is_issued_by(&self, issuer: &CertView<'_>) -> bool {
        if self.issuer != issuer.subject {
            return false;
        }
        match (self.aki, issuer.ski) {
            (Some(aki), Some(ski)) => aki == ski,
            _ => true,
        }
    }
}

/// Elige el certificado firmante entre los que tienen clave privada: primero el que no es de CA,
/// permite firmar y no es autoemitido (este último solo cuenta si hay más de uno). `None` si la
/// lista está vacía o algún certificado no se puede leer.
pub(crate) fn choose_signer(candidates: &[&[u8]]) -> Option<usize> {
    let views: Vec<CertView<'_>> = candidates
        .iter()
        .map(|c| CertView::parse(c))
        .collect::<SpResult<_>>()
        .ok()?;
    let several = views.len() > 1;
    let score = |v: &CertView<'_>| (!v.is_ca, v.can_sign(), !(several && v.is_self_issued()));
    // `max_by_key` se queda con el último empate: recorrer al revés conserva el primero.
    views
        .iter()
        .enumerate()
        .rev()
        .max_by_key(|(_, v)| score(v))
        .map(|(i, _)| i)
}

/// Profundidad máxima de la cadena que se incluye.
const MAX_CHAIN: usize = 8;

/// Intermedias del firmante hasta la raíz (sin incluirla), con los certificados del `.pfx`.
pub(crate) fn build_chain(leaf: &[u8], others: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut chain: Vec<Vec<u8>> = Vec::new();
    let Ok(leaf_view) = CertView::parse(leaf) else {
        return chain;
    };
    if leaf_view.is_self_issued() {
        return chain;
    }
    // Último eslabón (DER propio) para no prestar del vector que crece.
    let mut current = leaf.to_vec();
    while chain.len() < MAX_CHAIN {
        let Ok(cur) = CertView::parse(&current) else {
            break;
        };
        let found = others
            .iter()
            .filter(|c| c.as_slice() != leaf && !chain.contains(c))
            .find(|c| CertView::parse(c).is_ok_and(|v| cur.is_issued_by(&v)));
        let Some(issuer) = found else {
            break;
        };
        if CertView::parse(issuer).is_ok_and(|v| v.is_self_issued()) {
            break; // raíz: no hace falta incluirla
        }
        chain.push(issuer.clone());
        current = issuer.clone();
    }
    chain
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cert(name: &str) -> Vec<u8> {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/sign/certs")
            .join(format!("{name}.der"));
        std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
    }

    #[test]
    fn parses_extensions() {
        let raiz = cert("raiz");
        let v = CertView::parse(&raiz).unwrap_or_else(|e| panic!("{e}"));
        assert!(v.is_ca && v.is_self_issued() && !v.can_sign());
        let hoja = cert("hoja");
        let h = CertView::parse(&hoja).unwrap_or_else(|e| panic!("{e}"));
        assert!(!h.is_ca && h.can_sign() && h.ski.is_some() && h.aki.is_some());
        assert!(h.has_document_purpose(), "sin EKU");
        let nosign = cert("nosign");
        assert!(
            !CertView::parse(&nosign)
                .unwrap_or_else(|e| panic!("{e}"))
                .can_sign()
        );
    }

    #[test]
    fn signer_is_the_leaf_not_a_ca_or_root() {
        let (raiz, inter, hoja, nosign) =
            (cert("raiz"), cert("inter"), cert("hoja"), cert("nosign"));
        assert_eq!(choose_signer(&[&raiz, &inter, &hoja]), Some(2));
        assert_eq!(choose_signer(&[&hoja, &raiz]), Some(0));
        // Entre un certificado sin uso de firma y uno que sí firma, el que firma.
        assert_eq!(choose_signer(&[&nosign, &hoja]), Some(1));
        // Uno solo: ese, aunque sea autoemitido (luego se comprueba si puede firmar).
        assert_eq!(choose_signer(&[&raiz]), Some(0));
        // Empate: el primero.
        assert_eq!(choose_signer(&[&hoja, &hoja]), Some(0));
        assert_eq!(choose_signer(&[]), None);
    }

    #[test]
    fn chain_uses_key_identifiers_for_same_name_issuers() {
        let (raiz, vieja, nueva, hoja) = (
            cert("raiz"),
            cert("intervieja"),
            cert("internueva"),
            cert("hojarenovada"),
        );
        let chain = build_chain(&hoja, &[hoja.clone(), vieja.clone(), nueva.clone(), raiz]);
        assert_eq!(chain, vec![nueva]);
    }

    #[test]
    fn rejects_bad_subject_tag() {
        let mut hoja = cert("hoja");
        let sub = CertView::parse(&hoja)
            .unwrap_or_else(|e| panic!("{e}"))
            .subject
            .to_vec();
        let pos = hoja
            .windows(sub.len())
            .position(|w| w == sub.as_slice())
            .unwrap_or_else(|| panic!("subject"));
        hoja[pos] = 0x31;
        assert!(CertView::parse(&hoja).is_err());
    }
}
