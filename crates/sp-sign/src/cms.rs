//! CMS `SignedData` desacoplado con los atributos de PAdES B-B (RFC 5652, ETSI EN 319 122-1):
//! `contentType`, `messageDigest` y `signing-certificate-v2`; sin `signingTime` (la hora va en
//! `/M` del diccionario de firma).

use sp_core::{ErrorCode, SpError, SpResult};

use crate::cert::CertView;
use crate::der::{
    self, BIT_STRING, INTEGER, OCTET_STRING, OID, SEQUENCE, SET, Tlv, children, cons, ctx, tlv,
};
use crate::hash::sha256;

const OID_SIGNED_DATA: &[u64] = &[1, 2, 840, 113549, 1, 7, 2];
const OID_DATA: &[u64] = &[1, 2, 840, 113549, 1, 7, 1];
const OID_SHA256: &[u64] = &[2, 16, 840, 1, 101, 3, 4, 2, 1];
const OID_CONTENT_TYPE: &[u64] = &[1, 2, 840, 113549, 1, 9, 3];
const OID_MESSAGE_DIGEST: &[u64] = &[1, 2, 840, 113549, 1, 9, 4];
const OID_SIGNING_CERT_V2: &[u64] = &[1, 2, 840, 113549, 1, 9, 16, 2, 47];
pub(crate) const OID_RSA: &[u64] = &[1, 2, 840, 113549, 1, 1, 1];
pub(crate) const OID_EC_PUBLIC_KEY: &[u64] = &[1, 2, 840, 10045, 2, 1];
pub(crate) const OID_P256: &[u64] = &[1, 2, 840, 10045, 3, 1, 7];
pub(crate) const OID_P384: &[u64] = &[1, 3, 132, 0, 34];
const OID_ECDSA_SHA256: &[u64] = &[1, 2, 840, 10045, 4, 3, 2];

/// Familia de la clave, para elegir `signatureAlgorithm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SigFamily {
    Rsa,
    Ecdsa,
}

/// `SignedAttributes` codificados con etiqueta `SET` (lo que se firma, RFC 5652 §5.4).
pub(crate) fn signed_attributes(cert_der: &[u8], digest: &[u8; 32]) -> SpResult<Vec<u8>> {
    let cert = CertView::parse(cert_der)?;
    let attr =
        |oid: &[u64], value: Vec<u8>| cons(SEQUENCE, &[&der::oid(oid), &der::set_of(vec![value])]);

    let content_type = attr(OID_CONTENT_TYPE, der::oid(OID_DATA));
    let message_digest = attr(OID_MESSAGE_DIGEST, tlv(OCTET_STRING, digest));

    // ESSCertIDv2 { hashAlgorithm DEFAULT sha256 (omitido), certHash, issuerSerial }.
    let cert_hash = sha256(&[cert_der])?;
    let general_names = cons(SEQUENCE, &[&tlv(ctx(4), cert.issuer)]);
    let issuer_serial = cons(SEQUENCE, &[&general_names, cert.serial]);
    let ess_cert_id = cons(SEQUENCE, &[&tlv(OCTET_STRING, &cert_hash), &issuer_serial]);
    let signing_cert = cons(SEQUENCE, &[&cons(SEQUENCE, &[&ess_cert_id])]);
    let signing_cert_v2 = attr(OID_SIGNING_CERT_V2, signing_cert);

    Ok(der::set_of(vec![
        content_type,
        message_digest,
        signing_cert_v2,
    ]))
}

/// Firma ECDSA de CNG (`r || s`, mitades iguales) a `Ecdsa-Sig-Value` DER.
pub(crate) fn ecdsa_raw_to_der(raw: &[u8]) -> SpResult<Vec<u8>> {
    if raw.is_empty() || !raw.len().is_multiple_of(2) {
        return Err(SpError::with_detail(
            ErrorCode::EngineFailed,
            "firma ECDSA con longitud impar",
        ));
    }
    let (r, s) = raw.split_at(raw.len() / 2);
    Ok(cons(SEQUENCE, &[&der::uint(r), &der::uint(s)]))
}

/// `ContentInfo { signedData }` completo.
pub(crate) fn assemble(
    cert_der: &[u8],
    chain: &[Vec<u8>],
    signed_attrs: &[u8],
    family: SigFamily,
    signature: &[u8],
) -> SpResult<Vec<u8>> {
    let cert = CertView::parse(cert_der)?;
    let (attrs, _) = der::read(signed_attrs)
        .filter(|(t, _)| t.tag == SET)
        .ok_or_else(|| SpError::with_detail(ErrorCode::EngineFailed, "atributos mal formados"))?;

    let sha256_alg = der::alg_id(OID_SHA256, false);
    let sig_alg = match family {
        SigFamily::Rsa => der::alg_id(OID_RSA, true),
        SigFamily::Ecdsa => der::alg_id(OID_ECDSA_SHA256, false),
    };
    let sid = cons(SEQUENCE, &[cert.issuer, cert.serial]);
    let signer_info = cons(
        SEQUENCE,
        &[
            &tlv(INTEGER, &[1]),
            &sid,
            &sha256_alg,
            &tlv(ctx(0), attrs.content),
            &sig_alg,
            &tlv(OCTET_STRING, signature),
        ],
    );

    let mut certs = Vec::with_capacity(chain.len() + 1);
    certs.push(cert_der.to_vec());
    certs.extend(chain.iter().cloned());
    let mut certs_set = der::set_of(certs);
    certs_set[0] = ctx(0); // [0] IMPLICIT SET OF Certificate

    let signed_data = cons(
        SEQUENCE,
        &[
            &tlv(INTEGER, &[1]),
            &der::set_of(vec![sha256_alg.clone()]),
            &cons(SEQUENCE, &[&der::oid(OID_DATA)]),
            &certs_set,
            &der::set_of(vec![signer_info]),
        ],
    );
    Ok(cons(
        SEQUENCE,
        &[&der::oid(OID_SIGNED_DATA), &tlv(ctx(0), &signed_data)],
    ))
}

/// OID de un `AlgorithmIdentifier` y su parámetro (si es un OID).
pub(crate) fn spki_algorithm<'a>(spki: &Tlv<'a>) -> Option<(&'a [u8], Option<&'a [u8]>)> {
    let kids = children(spki.content)?;
    let alg = children(kids.first()?.content)?;
    let oid = alg.first().filter(|t| t.tag == OID)?.raw;
    let param = alg.get(1).filter(|t| t.tag == OID).map(|t| t.raw);
    Some((oid, param))
}

/// Bits del módulo de una clave pública RSA.
pub(crate) fn rsa_modulus_bits(spki: &Tlv<'_>) -> Option<u32> {
    let kids = children(spki.content)?;
    let key = kids.get(1).filter(|t| t.tag == BIT_STRING)?;
    let (seq, _) = der::read(key.content.get(1..)?)?;
    let modulus = children(seq.content)?.first().copied()?;
    let m = modulus.content;
    let skip = m.iter().take_while(|b| **b == 0).count();
    let m = &m[skip..];
    let lead = u32::from(*m.first()?);
    let bits = (m.len() as u32 - 1) * 8 + (32 - lead.leading_zeros());
    Some(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecdsa_conversion_adds_sign_byte_and_trims() {
        let mut raw = vec![0u8; 64];
        raw[0] = 0x80; // r con el bit alto: necesita 0x00 delante
        raw[32] = 0x00;
        raw[33] = 0x01; // s con un cero de sobra delante
        let der = ecdsa_raw_to_der(&raw).unwrap_or_else(|e| panic!("{e}"));
        let (seq, rest) = der::read(&der).unwrap_or_else(|| panic!("lee"));
        assert!(rest.is_empty());
        let k = children(seq.content).unwrap_or_else(|| panic!("hijos"));
        assert_eq!(k[0].content.len(), 33);
        assert_eq!(k[0].content[0], 0);
        assert_eq!(k[1].content.len(), 31);
        assert!(ecdsa_raw_to_der(&[1, 2, 3]).is_err());
    }
}
