//! Abrir y usar los `.pfx` no deja nada en el sistema: ni certificados en los almacenes del
//! usuario ni contenedores de claves en disco. Binario aparte (una sola prueba) para que nada
//! más corra a la vez dentro del proceso.
// Firma con la API de Windows; fuera de Windows `sp-sign` aún no firma (ver `available`).
#![cfg(windows)]
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use common::*;
use sp_sign::sha256;
use windows::Win32::Security::Cryptography::{
    CERT_OPEN_STORE_FLAGS, CERT_STORE_OPEN_EXISTING_FLAG, CERT_STORE_PROV_SYSTEM_W,
    CERT_STORE_READONLY_FLAG, CERT_SYSTEM_STORE_CURRENT_USER, CertCloseStore,
    CertEnumCertificatesInStore, CertOpenStore,
};
use windows::core::HSTRING;

const STORES: &[&str] = &[
    "My",
    "Root",
    "CA",
    "Trust",
    "TrustedPeople",
    "TrustedPublisher",
    "AddressBook",
    "Disallowed",
    "REQUEST",
    "SmartCardRoot",
    "UserDS",
];

/// (almacén, DER) de cada certificado de los almacenes del usuario actual.
fn store_snapshot() -> BTreeSet<(String, Vec<u8>)> {
    let mut out = BTreeSet::new();
    for name in STORES {
        let wide = HSTRING::from(*name);
        // SAFETY: nombre UTF-16 válido durante la llamada; el almacén se cierra abajo.
        let store = unsafe {
            CertOpenStore(
                CERT_STORE_PROV_SYSTEM_W,
                Default::default(),
                None,
                CERT_OPEN_STORE_FLAGS(
                    CERT_SYSTEM_STORE_CURRENT_USER
                        | CERT_STORE_READONLY_FLAG.0
                        | CERT_STORE_OPEN_EXISTING_FLAG.0,
                ),
                Some(wide.as_ptr().cast()),
            )
        };
        let Ok(store) = store else {
            out.insert((format!("{name}: no existe"), Vec::new()));
            continue;
        };
        let mut prev = None;
        loop {
            // SAFETY: `prev` es el contexto anterior de esta enumeración (la API lo libera).
            let cur = unsafe { CertEnumCertificatesInStore(store, prev) };
            if cur.is_null() {
                break;
            }
            // SAFETY: contexto válido hasta la siguiente llamada.
            let der = unsafe {
                let c = &*cur;
                std::slice::from_raw_parts(c.pbCertEncoded, c.cbCertEncoded as usize).to_vec()
            };
            out.insert(((*name).to_owned(), der));
            prev = Some(cur.cast_const());
        }
        // SAFETY: almacén abierto arriba, cerrado una vez.
        unsafe { CertCloseStore(Some(store), 0).unwrap() };
    }
    out
}

/// Archivos (ruta, tamaño, fecha) bajo las carpetas donde Windows guarda claves y certificados
/// del usuario.
fn key_files_snapshot() -> BTreeSet<(PathBuf, u64, Option<std::time::SystemTime>)> {
    fn walk(dir: &Path, out: &mut BTreeSet<(PathBuf, u64, Option<std::time::SystemTime>)>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(md) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if md.is_dir() {
                walk(&p, out);
            } else {
                out.insert((p, md.len(), md.modified().ok()));
            }
        }
    }
    let mut out = BTreeSet::new();
    let appdata = PathBuf::from(std::env::var_os("APPDATA").unwrap());
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
    let all_users = PathBuf::from(std::env::var_os("ALLUSERSPROFILE").unwrap());
    for dir in [
        appdata.join("Microsoft").join("Crypto"),
        appdata.join("Microsoft").join("SystemCertificates"),
        local.join("Microsoft").join("Crypto"),
        // Claves de equipo (`RSA/MachineKeys`, `Keys`, `SystemKeys`) y claves maestras DPAPI del usuario.
        all_users.join("Microsoft").join("Crypto"),
        appdata.join("Microsoft").join("Protect"),
    ] {
        walk(&dir, &mut out);
    }
    out
}

#[test]
fn opening_and_signing_leaves_no_trace_in_the_system() {
    let stores_before = store_snapshot();
    let files_before = key_files_snapshot();
    assert!(
        stores_before.iter().any(|(s, _)| s == "Root"),
        "la enumeración de almacenes no funciona"
    );

    let digest = sha256(&[b"contenido"]).unwrap();
    for (name, pw) in [
        ("rsa2048.pfx", PW),
        ("rsa4096.pfx", PW),
        ("ec-p256.pfx", PW),
        ("ec-p384.pfx", PW),
        ("cadena.pfx", PW),
        ("caducado.pfx", PW),
        ("futuro.pfx", PW),
        ("legado-3des.pfx", PW),
        ("vacia.pfx", ""),
        ("acentos.pfx", PW_ACENTOS),
        ("eku-servidor.pfx", PW),
        ("eku-documentos.pfx", PW),
        ("cadena-renovada.pfx", PW),
    ] {
        let s = open_pw(&fixture(name), pw).unwrap_or_else(|e| panic!("{name}: {e}"));
        let cms = s.sign_detached(&digest).unwrap();
        assert!(!cms.is_empty());
        drop(s);
    }
    // Caminos de error: también deben liberar y no dejar nada.
    for (name, pw) in [
        ("rsa2048.pfx", "mala"),
        ("sin-clave.pfx", PW),
        ("sin-uso-firma.pfx", PW),
    ] {
        assert!(open_pw(&fixture(name), pw).is_err(), "{name}");
    }

    assert_eq!(
        store_snapshot(),
        stores_before,
        "cambió un almacén de certificados"
    );
    let files_after = key_files_snapshot();
    let added: Vec<_> = files_after.difference(&files_before).collect();
    let removed: Vec<_> = files_before.difference(&files_after).collect();
    assert!(
        added.is_empty() && removed.is_empty(),
        "cambiaron archivos de claves: +{added:?} -{removed:?}"
    );
}
