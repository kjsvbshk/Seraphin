//! Utilidades de las pruebas: fixtures, verificación (API de Windows o `sp_sign` en macOS) y
//! lectura DER.
#![allow(dead_code, clippy::unwrap_used)]

use std::path::PathBuf;

#[cfg(windows)]
use windows::Win32::Security::Cryptography::{
    CERT_CONTEXT, CRYPT_VERIFY_MESSAGE_PARA, CertFreeCertificateContext,
    CryptVerifyDetachedMessageSignature, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};

/// Abre con una contraseña de prueba (el `Password` se borra al soltarse).
pub fn open_pw(path: &std::path::Path, pw: &str) -> sp_core::SpResult<sp_sign::Signer> {
    sp_sign::Signer::open(path, sp_sign::Password::from(pw.to_owned()))
}

pub const PW: &str = "Seraphin-prueba-1";
pub const PW_ACENTOS: &str = "contraseña-Ñandú-áé";

pub fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/sign")
        .join(name)
}

/// En macOS no hay API del sistema: se usa la verificación portable de `sp_sign` (la
/// comprobación independiente con `openssl` va en una prueba aparte).
#[cfg(not(windows))]
pub fn verify_detached(cms: &[u8], parts: &[&[u8]]) -> Result<Vec<u8>, String> {
    sp_sign::verify_detached(cms, parts).map_err(|e| e.to_string())
}

/// Verifica la firma desacoplada con `CryptVerifyDetachedMessageSignature` sobre las partes
/// firmadas y devuelve el DER del certificado firmante.
#[cfg(windows)]
pub fn verify_detached(cms: &[u8], parts: &[&[u8]]) -> Result<Vec<u8>, String> {
    let para = CRYPT_VERIFY_MESSAGE_PARA {
        cbSize: std::mem::size_of::<CRYPT_VERIFY_MESSAGE_PARA>() as u32,
        dwMsgAndCertEncodingType: (X509_ASN_ENCODING.0 | PKCS_7_ASN_ENCODING.0),
        ..Default::default()
    };
    let ptrs: Vec<*const u8> = parts.iter().map(|p| p.as_ptr()).collect();
    let lens: Vec<u32> = parts.iter().map(|p| p.len() as u32).collect();
    let mut signer: *mut CERT_CONTEXT = std::ptr::null_mut();
    // SAFETY: punteros y longitudes válidos durante la llamada; `signer` se libera abajo.
    let res = unsafe {
        CryptVerifyDetachedMessageSignature(
            &para,
            0,
            cms,
            parts.len() as u32,
            ptrs.as_ptr(),
            lens.as_ptr(),
            Some(&mut signer),
        )
    };
    match res {
        Ok(()) => {
            // SAFETY: `signer` es un contexto válido devuelto por la API.
            let der = unsafe {
                let c = &*signer;
                std::slice::from_raw_parts(c.pbCertEncoded, c.cbCertEncoded as usize).to_vec()
            };
            // SAFETY: contexto propio, liberado una vez.
            unsafe {
                let _ = CertFreeCertificateContext(Some(signer));
            }
            Ok(der)
        }
        Err(e) => Err(format!("{:#010x}", e.code().0)),
    }
}

/// Un elemento DER (etiqueta de un byte).
#[derive(Clone, Copy, Debug)]
pub struct Tlv<'a> {
    pub tag: u8,
    pub content: &'a [u8],
    pub raw: &'a [u8],
}

pub fn read(input: &[u8]) -> (Tlv<'_>, &[u8]) {
    let tag = input[0];
    let first = input[1] as usize;
    let (len, hdr) = if first < 0x80 {
        (first, 2)
    } else {
        let n = first & 0x7f;
        let mut len = 0usize;
        for b in &input[2..2 + n] {
            len = (len << 8) | *b as usize;
        }
        (len, 2 + n)
    };
    let raw = &input[..hdr + len];
    (
        Tlv {
            tag,
            content: &input[hdr..hdr + len],
            raw,
        },
        &input[hdr + len..],
    )
}

pub fn children(content: &[u8]) -> Vec<Tlv<'_>> {
    let mut out = Vec::new();
    let mut rest = content;
    while !rest.is_empty() {
        let (t, r) = read(rest);
        out.push(t);
        rest = r;
    }
    out
}

/// Codificación DER de un OID a partir de sus arcos.
pub fn oid(arcs: &[u64]) -> Vec<u8> {
    let mut body = vec![(arcs[0] * 40 + arcs[1]) as u8];
    for &a in &arcs[2..] {
        let mut stack = vec![(a & 0x7f) as u8];
        let mut v = a >> 7;
        while v > 0 {
            stack.push((v & 0x7f) as u8 | 0x80);
            v >>= 7;
        }
        stack.reverse();
        body.extend(stack);
    }
    let mut out = vec![0x06, body.len() as u8];
    out.extend(body);
    out
}

/// Partes del CMS que comprueban las pruebas.
pub struct Parsed<'a> {
    pub content_type: Tlv<'a>,
    pub signed_data_version: Vec<u8>,
    pub digest_algorithms: Vec<Tlv<'a>>,
    pub encap: Vec<Tlv<'a>>,
    pub certificates: Vec<Tlv<'a>>,
    pub signer_infos: Vec<Tlv<'a>>,
    /// Hijos de SignerInfo.
    pub signer: Vec<Tlv<'a>>,
    /// Atributos firmados (cada uno SEQUENCE { OID, SET }).
    pub signed_attrs: Tlv<'a>,
}

pub fn parse_cms(cms: &[u8]) -> Parsed<'_> {
    let (ci, rest) = read(cms);
    assert!(rest.is_empty(), "bytes sobrantes tras ContentInfo");
    assert_eq!(ci.tag, 0x30);
    let ci_kids = children(ci.content);
    assert_eq!(ci_kids.len(), 2);
    assert_eq!(ci_kids[1].tag, 0xA0);
    let (sd, _) = read(ci_kids[1].content);
    let sd_kids = children(sd.content);
    let mut idx = 0;
    let version = sd_kids[idx].content.to_vec();
    idx += 1;
    let digest_algorithms = children(sd_kids[idx].content);
    idx += 1;
    let encap = children(sd_kids[idx].content);
    idx += 1;
    let mut certificates = Vec::new();
    if sd_kids[idx].tag == 0xA0 {
        certificates = children(sd_kids[idx].content);
        idx += 1;
    }
    assert_eq!(sd_kids[idx].tag, 0x31, "signerInfos");
    let signer_infos = children(sd_kids[idx].content);
    let signer = children(signer_infos[0].content);
    let signed_attrs = *signer.iter().find(|t| t.tag == 0xA0).unwrap();
    Parsed {
        content_type: ci_kids[0],
        signed_data_version: version,
        digest_algorithms,
        encap,
        certificates,
        signer_infos,
        signer,
        signed_attrs,
    }
}

/// Subject (DER) de un certificado.
pub fn cert_subject(cert: &[u8]) -> Vec<u8> {
    let (c, _) = read(cert);
    let tbs = children(children(c.content)[0].content);
    let off = usize::from(tbs[0].tag == 0xA0);
    tbs[off + 4].raw.to_vec()
}
