// Firma con la API de Windows o con RustCrypto en macOS; en otros sistemas `sp-sign` no firma
// (ver `available`).
#![cfg(any(windows, target_os = "macos"))]
#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use sp_core::ErrorCode;
use sp_sign::{KeyAlgorithm, Password, PurposeNotice, Signer, ValidityNotice, sha256};

const CONTENT_A: &[u8] = b"%PDF-1.7 primera parte del documento ";
const CONTENT_B: &[u8] = b" segunda parte tras /Contents %%EOF";

const OID_SIGNED_DATA: &[u64] = &[1, 2, 840, 113549, 1, 7, 2];
const OID_DATA: &[u64] = &[1, 2, 840, 113549, 1, 7, 1];
const OID_SHA256: &[u64] = &[2, 16, 840, 1, 101, 3, 4, 2, 1];
const OID_CONTENT_TYPE: &[u64] = &[1, 2, 840, 113549, 1, 9, 3];
const OID_MESSAGE_DIGEST: &[u64] = &[1, 2, 840, 113549, 1, 9, 4];
const OID_SIGNING_TIME: &[u64] = &[1, 2, 840, 113549, 1, 9, 5];
const OID_SIGNING_CERT_V2: &[u64] = &[1, 2, 840, 113549, 1, 9, 16, 2, 47];
const OID_RSA: &[u64] = &[1, 2, 840, 113549, 1, 1, 1];
const OID_ECDSA_SHA256: &[u64] = &[1, 2, 840, 10045, 4, 3, 2];

fn open(name: &str, pw: &str) -> Signer {
    open_pw(&fixture(name), pw).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Firma las dos partes y comprueba la firma (Windows o `sp_sign` en macOS); devuelve el CMS.
fn sign_and_verify(signer: &Signer) -> Vec<u8> {
    let digest = sha256(&[CONTENT_A, CONTENT_B]).unwrap();
    let cms = signer.sign_detached(&digest).unwrap();
    let cert = verify_detached(&cms, &[CONTENT_A, CONTENT_B]).expect("la firma no verifica");
    assert_eq!(cert, signer.certificate_der(), "firmante distinto");
    // Alterar un byte del contenido rompe la verificación.
    let mut tampered = CONTENT_A.to_vec();
    tampered[0] ^= 1;
    assert!(verify_detached(&cms, &[&tampered, CONTENT_B]).is_err());
    assert!(
        cms.len() <= signer.max_signature_len(),
        "{} > {}",
        cms.len(),
        signer.max_signature_len()
    );
    cms
}

#[test]
fn sha256_matches_known_vector_and_concatenation() {
    let d = sha256(&[b"abc"]).unwrap();
    let hex: String = d.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        hex,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(sha256(&[b"a", b"", b"bc"]).unwrap(), d);
}

#[test]
fn rsa_2048_signs_and_verifies() {
    let s = open("rsa2048.pfx", PW);
    assert_eq!(s.subject_name(), "Prueba Seraphin RSA 2048");
    assert_eq!(s.key_algorithm(), KeyAlgorithm::Rsa { bits: 2048 });
    assert_eq!(s.validity_notice(), None);
    sign_and_verify(&s);
}

#[test]
fn rsa_4096_signs_and_verifies() {
    let s = open("rsa4096.pfx", PW);
    assert_eq!(s.key_algorithm(), KeyAlgorithm::Rsa { bits: 4096 });
    sign_and_verify(&s);
}

#[test]
fn ecdsa_p256_signs_and_verifies() {
    let s = open("ec-p256.pfx", PW);
    assert_eq!(s.key_algorithm(), KeyAlgorithm::EcdsaP256);
    let cms = sign_and_verify(&s);
    let p = parse_cms(&cms);
    let sig_alg = children(p.signer[4].content);
    assert_eq!(sig_alg[0].raw, oid(OID_ECDSA_SHA256).as_slice());
    assert_eq!(sig_alg.len(), 1, "ecdsa-with-SHA256 sin parámetros");
}

#[test]
fn ecdsa_p384_signs_and_verifies() {
    let s = open("ec-p384.pfx", PW);
    assert_eq!(s.key_algorithm(), KeyAlgorithm::EcdsaP384);
    sign_and_verify(&s);
}

#[test]
fn legacy_3des_pfx_signs() {
    sign_and_verify(&open("legado-3des.pfx", PW));
}

#[test]
fn empty_password_pfx_opens() {
    let s = open("vacia.pfx", "");
    assert_eq!(s.subject_name(), "Prueba Seraphin sin contraseña");
    sign_and_verify(&s);
}

#[test]
fn accented_password_and_subject() {
    let s = open("acentos.pfx", PW_ACENTOS);
    assert_eq!(s.subject_name(), "Firmante de Prueba Ñandú");
    sign_and_verify(&s);
}

#[test]
fn chain_includes_intermediate_but_not_root() {
    let s = open("cadena.pfx", PW);
    assert_eq!(s.subject_name(), "Prueba Seraphin con cadena");
    let cms = sign_and_verify(&s);
    let p = parse_cms(&cms);
    assert_eq!(p.certificates.len(), 2, "firmante + intermedia");
    let subjects: Vec<Vec<u8>> = p.certificates.iter().map(|c| cert_subject(c.raw)).collect();
    let has = |cn: &str| {
        subjects
            .iter()
            .any(|s| s.windows(cn.len()).any(|w| w == cn.as_bytes()))
    };
    assert!(has("Prueba Seraphin con cadena"));
    assert!(has("Intermedia de Prueba Seraphin"));
    assert!(!has("Raíz de Prueba Seraphin"));
    // DER: SET OF ordenado.
    assert!(p.certificates[0].raw <= p.certificates[1].raw);
}

#[test]
fn wrong_password_is_password_error_without_leaking_it() {
    let secret = "clave-equivocada-XYZ";
    let err = open_pw(&fixture("rsa2048.pfx"), secret).unwrap_err();
    assert_eq!(err.code, ErrorCode::Password);
    assert!(err.user_detail);
    let shown = format!("{err} {err:?}");
    assert!(!shown.contains(secret), "{shown}");
}

#[test]
fn accented_pfx_with_ascii_password_fails() {
    let err = open_pw(&fixture("acentos.pfx"), "contrasena-Nandu-ae").unwrap_err();
    assert_eq!(err.code, ErrorCode::Password);
}

#[test]
fn pfx_without_private_key_is_unsupported() {
    let err = open_pw(&fixture("sin-clave.pfx"), PW).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(err.user_detail);
}

#[test]
fn certificate_without_signing_key_usage_is_refused() {
    let err = open_pw(&fixture("sin-uso-firma.pfx"), PW).unwrap_err();
    assert_eq!(err.code, ErrorCode::Unsupported);
    assert!(err.user_detail);
}

#[test]
fn expired_certificate_opens_with_notice() {
    let s = open("caducado.pfx", PW);
    assert_eq!(s.validity_notice(), Some(ValidityNotice::Expired));
    sign_and_verify(&s);
}

#[test]
fn not_yet_valid_certificate_opens_with_notice() {
    let s = open("futuro.pfx", PW);
    assert_eq!(s.validity_notice(), Some(ValidityNotice::NotYetValid));
    sign_and_verify(&s);
}

#[test]
fn debug_shows_subject_only() {
    let s = open("rsa2048.pfx", PW);
    let dbg = format!("{s:?}");
    assert!(dbg.contains("Prueba Seraphin RSA 2048"), "{dbg}");
    assert!(!dbg.contains(PW), "{dbg}");
}

#[test]
fn bad_paths_and_garbage_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no-existe.pfx");
    assert_eq!(open_pw(&missing, PW).unwrap_err().code, ErrorCode::Io);

    let wrong_ext = dir.path().join("cert.txt");
    std::fs::copy(fixture("rsa2048.pfx"), &wrong_ext).unwrap();
    assert_eq!(
        open_pw(&wrong_ext, PW).unwrap_err().code,
        ErrorCode::Unsupported
    );

    let garbage = dir.path().join("basura.pfx");
    std::fs::write(&garbage, b"esto no es un PKCS#12").unwrap();
    assert_eq!(
        open_pw(&garbage, PW).unwrap_err().code,
        ErrorCode::CorruptPdf
    );

    assert_eq!(
        open_pw(dir.path(), PW).unwrap_err().code,
        ErrorCode::Unsupported
    );

    // `.p12` también vale.
    let p12 = dir.path().join("cert.P12");
    std::fs::copy(fixture("rsa2048.pfx"), &p12).unwrap();
    assert!(open_pw(&p12, PW).is_ok());
}

#[test]
fn cms_is_pades_bb() {
    let s = open("rsa2048.pfx", PW);
    let digest = sha256(&[CONTENT_A, CONTENT_B]).unwrap();
    let cms = s.sign_detached(&digest).unwrap();
    let p = parse_cms(&cms);

    assert_eq!(p.content_type.raw, oid(OID_SIGNED_DATA).as_slice());
    assert_eq!(p.signed_data_version, vec![1]);
    assert_eq!(p.digest_algorithms.len(), 1);
    let dalg = children(p.digest_algorithms[0].content);
    assert_eq!(dalg[0].raw, oid(OID_SHA256).as_slice());
    // Desacoplada: solo eContentType = id-data, sin eContent.
    assert_eq!(p.encap.len(), 1);
    assert_eq!(p.encap[0].raw, oid(OID_DATA).as_slice());
    assert_eq!(p.certificates.len(), 1, "autofirmado: solo el firmante");
    assert_eq!(p.certificates[0].raw, s.certificate_der());
    assert_eq!(p.signer_infos.len(), 1);

    // SignerInfo: version 1, issuerAndSerialNumber, sha256, [0] atributos, rsaEncryption, firma.
    assert_eq!(p.signer[0].content, &[1]);
    assert_eq!(p.signer[1].tag, 0x30);
    assert_eq!(
        children(p.signer[2].content)[0].raw,
        oid(OID_SHA256).as_slice()
    );
    assert_eq!(p.signer[3].tag, 0xA0);
    assert_eq!(
        children(p.signer[4].content)[0].raw,
        oid(OID_RSA).as_slice()
    );
    assert_eq!(p.signer[5].tag, 0x04);
    assert_eq!(p.signer[5].content.len(), 256);
    assert_eq!(p.signer.len(), 6, "sin atributos sin firmar");

    let attrs = children(p.signed_attrs.content);
    let find = |o: &[u64]| {
        let enc = oid(o);
        attrs
            .iter()
            .find(|a| children(a.content)[0].raw == enc.as_slice())
            .map(|a| children(a.content)[1])
    };
    assert_eq!(attrs.len(), 3);
    assert!(find(OID_SIGNING_TIME).is_none(), "sin signingTime");

    let ct = children(find(OID_CONTENT_TYPE).unwrap().content);
    assert_eq!(ct[0].raw, oid(OID_DATA).as_slice());

    let md = children(find(OID_MESSAGE_DIGEST).unwrap().content);
    assert_eq!(md[0].tag, 0x04);
    assert_eq!(md[0].content, digest.as_slice());

    // signing-certificate-v2: SigningCertificateV2 { certs { ESSCertIDv2 { certHash, issuerSerial } } }
    let scv2 = children(find(OID_SIGNING_CERT_V2).unwrap().content);
    let certs = children(scv2[0].content);
    let ess_ids = children(certs[0].content);
    assert_eq!(ess_ids.len(), 1);
    let ess = children(ess_ids[0].content);
    assert_eq!(ess[0].tag, 0x04, "hashAlgorithm sha256 omitido (DEFAULT)");
    assert_eq!(
        ess[0].content,
        sha256(&[s.certificate_der()]).unwrap().as_slice()
    );
    assert_eq!(ess[1].tag, 0x30, "issuerSerial");

    // Atributos en orden DER (SET OF ordenado).
    for w in attrs.windows(2) {
        assert!(w[0].raw <= w[1].raw);
    }
}

#[test]
fn signer_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<Signer>();
}

#[test]
fn eku_without_document_purpose_opens_with_notice() {
    let s = open("eku-servidor.pfx", PW);
    assert_eq!(s.purpose_notice(), Some(PurposeNotice::NotForDocuments));
    assert_eq!(s.validity_notice(), None);
    sign_and_verify(&s);
}

#[test]
fn eku_document_signing_has_no_notice() {
    let s = open("eku-documentos.pfx", PW);
    assert_eq!(s.purpose_notice(), None);
    // Sin EKU tampoco hay aviso.
    assert_eq!(open("rsa2048.pfx", PW).purpose_notice(), None);
    sign_and_verify(&s);
}

#[test]
fn renewed_intermediate_is_picked_by_key_identifier() {
    let s = open("cadena-renovada.pfx", PW);
    assert_eq!(s.subject_name(), "Prueba Seraphin con intermedia renovada");
    let cms = sign_and_verify(&s);
    let p = parse_cms(&cms);
    let nueva = std::fs::read(fixture("certs/internueva.der")).unwrap();
    let vieja = std::fs::read(fixture("certs/intervieja.der")).unwrap();
    let raws: Vec<&[u8]> = p.certificates.iter().map(|c| c.raw).collect();
    assert_eq!(raws.len(), 2, "firmante + intermedia correcta");
    assert!(
        raws.contains(&nueva.as_slice()),
        "falta la intermedia que emitió al firmante"
    );
    assert!(
        !raws.contains(&vieja.as_slice()),
        "intermedia equivocada (mismo nombre)"
    );
}

#[test]
fn password_debug_is_redacted() {
    let pw = Password::from("muy-secreta".to_owned());
    let dbg = format!("{pw:?}");
    assert!(!dbg.contains("muy-secreta"), "{dbg}");
}

/// Comprobación independiente con `openssl cms -verify` (solo macOS: en Windows ya verifica el
/// sistema). Se salta, diciendo por qué, si no hay `openssl` en el PATH.
#[cfg(target_os = "macos")]
#[test]
fn openssl_cms_verifies_detached_signatures() {
    use std::process::Command;
    if Command::new("openssl").arg("version").output().is_err() {
        eprintln!("SALTADA: no hay `openssl` en el PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let content = dir.path().join("contenido.bin");
    let sig = dir.path().join("firma.der");
    let all = [CONTENT_A, CONTENT_B].concat();
    std::fs::write(&content, &all).unwrap();
    for name in ["rsa2048.pfx", "ec-p256.pfx", "ec-p384.pfx", "cadena.pfx"] {
        let s = open(name, PW);
        let digest = sha256(&[CONTENT_A, CONTENT_B]).unwrap();
        std::fs::write(&sig, s.sign_detached(&digest).unwrap()).unwrap();
        // `-noverify`: la confianza en el certificado de prueba no se comprueba, solo la firma.
        let run = |content: &std::path::Path| {
            Command::new("openssl")
                .args([
                    "cms",
                    "-verify",
                    "-inform",
                    "DER",
                    "-binary",
                    "-noverify",
                    "-in",
                ])
                .arg(&sig)
                .arg("-content")
                .arg(content)
                .arg("-out")
                .arg(dir.path().join("salida.bin"))
                .output()
                .unwrap()
        };
        let ok = run(&content);
        assert!(
            ok.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&ok.stderr)
        );
        let bad = dir.path().join("alterado.bin");
        let mut tampered = all.clone();
        tampered[0] ^= 1;
        std::fs::write(&bad, tampered).unwrap();
        assert!(!run(&bad).status.success(), "{name}: debe fallar alterado");
    }
}
