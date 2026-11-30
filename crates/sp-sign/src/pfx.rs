//! Lectura efímera del `.pfx` con la API de Windows y firma con su clave.
//!
//! `PFXImportCertStore` con `PKCS12_NO_PERSIST_KEY` crea un almacén en memoria y una clave CNG
//! efímera: no se escribe ningún contenedor de claves ni se toca ningún almacén del sistema.
//! Todo se libera en `Drop` (también si `open` falla a medias). La contraseña y el contenido del
//! `.pfx` se copian solo a búferes que se borran al terminar y nunca aparecen en errores ni en
//! `Debug`.

use std::fmt;
use std::io::Read;
use std::path::Path;

use sp_core::{ErrorCode, SpError, SpResult};
use windows::Win32::Security::Cryptography::{
    BCRYPT_PKCS1_PADDING_INFO, BCRYPT_SHA256_ALGORITHM, CERT_CONTEXT, CERT_KEY_CONTEXT,
    CERT_KEY_CONTEXT_PROP_ID, CERT_KEY_SPEC, CERT_NAME_SIMPLE_DISPLAY_TYPE, CERT_NCRYPT_KEY_SPEC,
    CRYPT_ACQUIRE_CACHE_FLAG, CRYPT_ACQUIRE_COMPARE_KEY_FLAG, CRYPT_ACQUIRE_ONLY_NCRYPT_KEY_FLAG,
    CRYPT_ACQUIRE_SILENT_FLAG, CRYPT_INTEGER_BLOB, CertCloseStore, CertDuplicateCertificateContext,
    CertEnumCertificatesInStore, CertFreeCertificateContext, CertGetCertificateContextProperty,
    CertGetNameStringW, CertVerifyTimeValidity, CryptAcquireCertificatePrivateKey, HCERTSTORE,
    HCRYPTPROV_OR_NCRYPT_KEY_HANDLE, NCRYPT_HANDLE, NCRYPT_KEY_HANDLE, NCRYPT_PAD_PKCS1_FLAG,
    NCRYPT_SILENT_FLAG, NCryptFreeObject, NCryptSignHash, PFXImportCertStore, PFXIsPFXBlob,
    PKCS12_ALWAYS_CNG_KSP, PKCS12_NO_PERSIST_KEY,
};
use windows::core::{BOOL, PCWSTR};

use crate::cert::{self, CertView};
use crate::cms::{self, SigFamily};
use crate::der;
use crate::hash::sha256;
use crate::password::Password;
use crate::password::wipe;

/// Tamaño máximo de un `.pfx` (los reales ocupan unos pocos KB).
const MAX_PFX_BYTES: u64 = 1 << 20;
/// `HRESULT_FROM_WIN32(ERROR_INVALID_PASSWORD)`.
const E_INVALID_PASSWORD: i32 = 0x8007_0056_u32 as i32;
/// RSA de menos bits se rechaza por débil.
const MIN_RSA_BITS: u32 = 2048;

/// Tipo de clave del certificado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyAlgorithm {
    /// RSA (firma PKCS#1 v1.5 con SHA-256).
    Rsa { bits: u32 },
    /// ECDSA sobre P-256 (ecdsa-with-SHA256).
    EcdsaP256,
    /// ECDSA sobre P-384 (ecdsa-with-SHA256: el resumen de PAdES aquí es siempre SHA-256).
    EcdsaP384,
}

impl KeyAlgorithm {
    fn family(self) -> SigFamily {
        match self {
            Self::Rsa { .. } => SigFamily::Rsa,
            Self::EcdsaP256 | Self::EcdsaP384 => SigFamily::Ecdsa,
        }
    }
}

/// Aviso sobre la validez del certificado: se puede firmar igual (lo decide el usuario), pero
/// un lector mostrará la firma como no válida o dudosa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ValidityNotice {
    /// El certificado ya caducó.
    Expired,
    /// El certificado todavía no es válido.
    NotYetValid,
}

/// Aviso sobre el propósito del certificado: su uso extendido (EKU) no incluye la firma de
/// documentos ni el correo protegido. Se puede firmar igual; un lector puede advertirlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PurposeNotice {
    /// El EKU no incluye documentSigning, emailProtection, anyExtendedKeyUsage ni los de firma de
    /// documentos de Adobe o Microsoft.
    NotForDocuments,
}

/// Búfer que se sobrescribe con ceros al soltarse (contraseña UTF-16 y bytes del `.pfx`).
struct Wiped<T: Copy + Default>(Vec<T>);

impl<T: Copy + Default> Drop for Wiped<T> {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// Certificado con clave privada (contexto duplicado por nosotros). `Drop` libera la clave si
/// es nuestra y el contexto.
struct KeyedCert {
    cert: *const CERT_CONTEXT,
    key: NCRYPT_KEY_HANDLE,
    free_key: bool,
}

impl Drop for KeyedCert {
    fn drop(&mut self) {
        if self.free_key && self.key.0 != 0 {
            // SAFETY: clave devuelta por CryptAcquireCertificatePrivateKey con «caller free».
            let _ = unsafe { NCryptFreeObject(NCRYPT_HANDLE(self.key.0)) };
        }
        if !self.cert.is_null() {
            // SAFETY: contexto duplicado por nosotros, liberado una vez.
            let _ = unsafe { CertFreeCertificateContext(Some(self.cert)) };
        }
    }
}

/// Almacén en memoria del `.pfx`; se cierra al soltarse (después de los certificados).
struct StoreGuard(HCERTSTORE);

impl Drop for StoreGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: almacén en memoria abierto por PFXImportCertStore, cerrado una vez.
            let _ = unsafe { CertCloseStore(Some(self.0), 0) };
        }
    }
}

/// Certificado del `.pfx` abierto con su clave privada efímera; `Drop` lo libera todo.
pub struct Signer {
    // Orden de los campos = orden de liberación: el certificado y su clave antes que el almacén.
    keyed: KeyedCert,
    _store: StoreGuard,
    cert_der: Vec<u8>,
    chain: Vec<Vec<u8>>,
    subject: String,
    algorithm: KeyAlgorithm,
    notice: Option<ValidityNotice>,
    purpose: Option<PurposeNotice>,
    max_len: usize,
}

// SAFETY: los handles de CryptoAPI/CNG son del proceso (no del hilo) y `Signer` es su único
// dueño, así que moverlo a otro hilo es correcto. No es `Sync`: no se garantiza que firmar a la
// vez desde varios hilos con el mismo handle de clave sea seguro.
unsafe impl Send for Signer {}

impl fmt::Debug for Signer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signer")
            .field("subject", &self.subject)
            .field("algorithm", &self.algorithm)
            .field("notice", &self.notice)
            .finish_non_exhaustive()
    }
}

fn unsupported(msg: &str) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, msg)
}

fn corrupt() -> SpError {
    SpError::with_user_detail(
        ErrorCode::CorruptPdf,
        "El archivo no es un certificado .pfx válido o está dañado.",
    )
}

/// Comprueba la ruta y lee el archivo en un búfer que se borra.
fn read_pfx(path: &Path) -> SpResult<Wiped<u8>> {
    let canon = std::fs::canonicalize(path)?;
    let md = std::fs::metadata(&canon)?;
    if !md.is_file() {
        return Err(unsupported("Elige un archivo de certificado .pfx o .p12."));
    }
    let ext_ok = canon
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pfx") || e.eq_ignore_ascii_case("p12"));
    if !ext_ok {
        return Err(unsupported("Elige un archivo de certificado .pfx o .p12."));
    }
    if md.len() > MAX_PFX_BYTES {
        return Err(SpError::new(ErrorCode::TooLarge));
    }
    // Capacidad exacta: sin realojar (no quedan copias del contenido en memoria liberada).
    let mut buf = Wiped(Vec::with_capacity(md.len() as usize + 1));
    std::fs::File::open(&canon)?
        .take(MAX_PFX_BYTES + 1)
        .read_to_end(&mut buf.0)?;
    if buf.0.len() as u64 > MAX_PFX_BYTES {
        return Err(SpError::new(ErrorCode::TooLarge));
    }
    Ok(buf)
}

/// Importa el PKCS#12 a un almacén en memoria con clave efímera.
fn import(pfx: &mut Wiped<u8>, password: &str) -> SpResult<HCERTSTORE> {
    let blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(pfx.0.len()).map_err(|_| SpError::new(ErrorCode::TooLarge))?,
        pbData: pfx.0.as_mut_ptr(),
    };
    // SAFETY: `blob` apunta a `pfx`, vivo durante la llamada.
    if !unsafe { PFXIsPFXBlob(&blob) }.as_bool() {
        return Err(corrupt());
    }
    let mut wide = Wiped(Vec::with_capacity(password.len() + 1));
    wide.0.extend(password.encode_utf16());
    wide.0.push(0);

    let attempt = |pw: PCWSTR| {
        // SAFETY: `blob` y `pw` (terminada en 0 o nula) son válidos durante la llamada.
        unsafe { PFXImportCertStore(&blob, pw, PKCS12_NO_PERSIST_KEY | PKCS12_ALWAYS_CNG_KSP) }
    };
    let mut res = attempt(PCWSTR(wide.0.as_ptr()));
    // Un PKCS#12 «sin contraseña» puede estar hecho con la cadena vacía o con NULL.
    if password.is_empty() && res.is_err() {
        res = attempt(PCWSTR::null());
    }
    res.map_err(|e| {
        if e.code().0 == E_INVALID_PASSWORD {
            SpError::with_user_detail(
                ErrorCode::Password,
                "La contraseña del certificado no es correcta.",
            )
        } else {
            // Mensaje fijo para la interfaz: el código de Windows no aporta al usuario.
            corrupt()
        }
    })
}

/// DER de un contexto de certificado.
///
/// # Safety
/// `ctx` debe ser un contexto válido.
unsafe fn encoded(ctx: *const CERT_CONTEXT) -> Vec<u8> {
    // SAFETY: por contrato, `ctx` es válido y su codificación tiene `cbCertEncoded` bytes.
    unsafe {
        let c = &*ctx;
        std::slice::from_raw_parts(c.pbCertEncoded, c.cbCertEncoded as usize).to_vec()
    }
}

fn subject_display(ctx: *const CERT_CONTEXT) -> String {
    // SAFETY: `ctx` válido; primera llamada para saber el tamaño (incluye el 0 final).
    let n = unsafe { CertGetNameStringW(ctx, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, None) };
    let mut buf = vec![0u16; n as usize];
    // SAFETY: búfer del tamaño pedido.
    let n =
        unsafe { CertGetNameStringW(ctx, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf)) };
    let len = (n as usize).saturating_sub(1).min(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn key_algorithm(cert: &CertView<'_>) -> SpResult<KeyAlgorithm> {
    let (alg, param) = cms::spki_algorithm(&cert.spki)
        .ok_or_else(|| unsupported("No se pudo leer la clave del certificado."))?;
    if alg == der::oid(cms::OID_RSA).as_slice() {
        let bits = cms::rsa_modulus_bits(&cert.spki)
            .ok_or_else(|| unsupported("No se pudo leer la clave del certificado."))?;
        if bits < MIN_RSA_BITS {
            return Err(unsupported(
                "La clave RSA del certificado es demasiado corta (menos de 2048 bits).",
            ));
        }
        return Ok(KeyAlgorithm::Rsa { bits });
    }
    if alg == der::oid(cms::OID_EC_PUBLIC_KEY).as_slice() {
        if param == Some(der::oid(cms::OID_P256).as_slice()) {
            return Ok(KeyAlgorithm::EcdsaP256);
        }
        if param == Some(der::oid(cms::OID_P384).as_slice()) {
            return Ok(KeyAlgorithm::EcdsaP384);
        }
    }
    Err(unsupported(
        "El tipo de clave del certificado no está soportado (usa RSA o ECDSA P-256/P-384).",
    ))
}

/// Clave CNG del certificado, si la tiene: `(handle, hay que liberarla)`.
///
/// Con `PKCS12_NO_PERSIST_KEY` la clave efímera queda en `CERT_KEY_CONTEXT_PROP_ID` (no hay
/// `CERT_KEY_PROV_INFO_PROP_ID`, que es lo que mira `CryptAcquireCertificatePrivateKey`), así
/// que se lee de ahí; esa clave pertenece al contexto del certificado y no se libera aparte.
fn private_key(cert: *const CERT_CONTEXT) -> Option<(NCRYPT_KEY_HANDLE, bool)> {
    let mut key = HCRYPTPROV_OR_NCRYPT_KEY_HANDLE(0);
    let mut spec = CERT_KEY_SPEC(0);
    let mut caller_free = BOOL(0);
    // SAFETY: `cert` válido; salidas en variables locales.
    let got = unsafe {
        CryptAcquireCertificatePrivateKey(
            cert,
            CRYPT_ACQUIRE_ONLY_NCRYPT_KEY_FLAG
                | CRYPT_ACQUIRE_SILENT_FLAG
                | CRYPT_ACQUIRE_CACHE_FLAG
                | CRYPT_ACQUIRE_COMPARE_KEY_FLAG,
            None,
            &mut key,
            Some(&mut spec),
            Some(&mut caller_free),
        )
    };
    // Con CRYPT_ACQUIRE_ONLY_NCRYPT_KEY_FLAG un éxito siempre es una clave CNG.
    if got.is_ok() && key.0 != 0 && spec == CERT_NCRYPT_KEY_SPEC {
        return Some((NCRYPT_KEY_HANDLE(key.0), caller_free.as_bool()));
    }
    let mut ctx = CERT_KEY_CONTEXT::default();
    let mut len = std::mem::size_of::<CERT_KEY_CONTEXT>() as u32;
    // SAFETY: `ctx` tiene el tamaño indicado en `len`.
    let res = unsafe {
        CertGetCertificateContextProperty(
            cert,
            CERT_KEY_CONTEXT_PROP_ID,
            Some(std::ptr::from_mut(&mut ctx).cast()),
            &mut len,
        )
    };
    if res.is_err() || ctx.dwKeySpec != CERT_NCRYPT_KEY_SPEC.0 {
        return None;
    }
    // SAFETY: con `CERT_NCRYPT_KEY_SPEC` el miembro activo de la unión es `hNCryptKey`.
    let key = unsafe { ctx.Anonymous.hNCryptKey };
    (key.0 != 0).then_some((key, false))
}

impl Signer {
    /// Abre el `.pfx` sin instalar nada en el sistema.
    ///
    /// # Errors
    /// - [`ErrorCode::Io`]: el archivo no existe o no se puede leer.
    /// - [`ErrorCode::Password`]: contraseña incorrecta.
    /// - [`ErrorCode::CorruptPdf`]: no es un PKCS#12 válido.
    /// - [`ErrorCode::Unsupported`]: no es un archivo `.pfx`/`.p12`, no lleva clave privada, el
    ///   certificado no permite firmar o su clave no está soportada.
    /// - [`ErrorCode::TooLarge`]: más de 1 MiB.
    ///
    /// Un certificado caducado o aún no válido, o con un uso extendido que no es de firma de
    /// documentos, se abre con aviso: ver [`Signer::validity_notice`] y
    /// [`Signer::purpose_notice`].
    ///
    /// La contraseña se recibe en propiedad ([`Password`]) y se borra de memoria en cuanto se
    /// importa el `.pfx`. Si el `.pfx` trae varios certificados con clave, se usa el que no es de
    /// CA, permite firmar y no es autoemitido.
    pub fn open(pfx: &Path, password: Password) -> SpResult<Signer> {
        let mut bytes = read_pfx(pfx)?;
        let store = StoreGuard(import(&mut bytes, password.as_str())?);
        drop(password);
        drop(bytes);

        // Todos los certificados del .pfx, y los que tienen clave privada (candidatos). Los
        // candidatos se declaran después del almacén: en un error se sueltan antes que él.
        let mut all: Vec<Vec<u8>> = Vec::new();
        let mut candidates: Vec<(KeyedCert, usize)> = Vec::new();
        let mut prev: Option<*const CERT_CONTEXT> = None;
        loop {
            // SAFETY: `prev` es el contexto anterior de esta enumeración (la API lo libera).
            let cur = unsafe { CertEnumCertificatesInStore(store.0, prev) };
            if cur.is_null() {
                break;
            }
            // SAFETY: `cur` es válido hasta la siguiente llamada a la enumeración.
            all.push(unsafe { encoded(cur) });
            if let Some((key, free_key)) = private_key(cur) {
                // SAFETY: duplicar mantiene vivo el contexto tras seguir enumerando.
                let cert = unsafe { CertDuplicateCertificateContext(Some(cur)) };
                candidates.push((
                    KeyedCert {
                        cert,
                        key,
                        free_key,
                    },
                    all.len() - 1,
                ));
            }
            prev = Some(cur.cast_const());
        }
        if candidates.is_empty() {
            return Err(unsupported(
                "El certificado no incluye la clave privada; vuelve a exportarlo con la clave.",
            ));
        }
        let ders: Vec<&[u8]> = candidates.iter().map(|(_, i)| all[*i].as_slice()).collect();
        let pick = cert::choose_signer(&ders).ok_or_else(cert::bad_cert)?;
        drop(ders);
        let (keyed, index) = candidates.swap_remove(pick);
        drop(candidates); // libera los demás candidatos

        let cert_der = all[index].clone();
        let view = CertView::parse(&cert_der)?;
        if !view.can_sign() {
            return Err(unsupported(
                "Este certificado no permite firmar documentos (su uso de clave no incluye la firma digital).",
            ));
        }
        let purpose = (!view.has_document_purpose()).then_some(PurposeNotice::NotForDocuments);
        let algorithm = key_algorithm(&view)?;

        // SAFETY: `pCertInfo` del contexto propio; `None` = hora actual.
        let validity = unsafe { CertVerifyTimeValidity(None, (*keyed.cert).pCertInfo) };
        let notice = match validity {
            v if v < 0 => Some(ValidityNotice::NotYetValid),
            v if v > 0 => Some(ValidityNotice::Expired),
            _ => None,
        };
        let subject = subject_display(keyed.cert);
        let chain = cert::build_chain(&cert_der, &all);

        let mut signer = Signer {
            keyed,
            _store: store,
            cert_der,
            chain,
            subject,
            algorithm,
            notice,
            purpose,
            max_len: 0,
        };
        signer.max_len = signer.compute_max_len()?;
        Ok(signer)
    }

    /// Nombre del firmante (CN del certificado) para la apariencia de la firma.
    pub fn subject_name(&self) -> String {
        self.subject.clone()
    }

    /// Tipo de clave del certificado.
    pub fn key_algorithm(&self) -> KeyAlgorithm {
        self.algorithm
    }

    /// `Some` si el certificado está caducado o aún no es válido (se puede firmar igual).
    pub fn validity_notice(&self) -> Option<ValidityNotice> {
        self.notice
    }

    /// `Some` si el uso extendido del certificado no es para firmar documentos (se puede firmar
    /// igual).
    pub fn purpose_notice(&self) -> Option<PurposeNotice> {
        self.purpose
    }

    /// DER del certificado firmante.
    pub fn certificate_der(&self) -> &[u8] {
        &self.cert_der
    }

    /// Cota superior de la longitud en bytes del CMS de [`Signer::sign_detached`], para
    /// reservar `/Contents`.
    pub fn max_signature_len(&self) -> usize {
        self.max_len
    }

    fn compute_max_len(&self) -> SpResult<usize> {
        let attrs = cms::signed_attributes(&self.cert_der, &[0xFF; 32])?;
        let dummy = match self.algorithm {
            KeyAlgorithm::Rsa { bits } => vec![0xFF; bits.div_ceil(8) as usize],
            KeyAlgorithm::EcdsaP256 => cms::ecdsa_raw_to_der(&[0xFF; 64])?,
            KeyAlgorithm::EcdsaP384 => cms::ecdsa_raw_to_der(&[0xFF; 96])?,
        };
        let cms = cms::assemble(
            &self.cert_der,
            &self.chain,
            &attrs,
            self.algorithm.family(),
            &dummy,
        )?;
        Ok(cms.len())
    }

    /// Firma CMS desacoplada (DER) PAdES B-B sobre el SHA-256 del contenido firmado (en un PDF,
    /// los dos tramos del `/ByteRange`).
    ///
    /// # Errors
    /// [`ErrorCode::EngineFailed`] si la API de Windows no puede firmar con la clave.
    pub fn sign_detached(&self, digest_sha256: &[u8; 32]) -> SpResult<Vec<u8>> {
        let attrs = cms::signed_attributes(&self.cert_der, digest_sha256)?;
        let to_sign = sha256(&[&attrs])?;
        let raw = self.sign_hash(&to_sign)?;
        let signature = match self.algorithm.family() {
            SigFamily::Rsa => raw,
            SigFamily::Ecdsa => cms::ecdsa_raw_to_der(&raw)?,
        };
        cms::assemble(
            &self.cert_der,
            &self.chain,
            &attrs,
            self.algorithm.family(),
            &signature,
        )
    }

    fn sign_hash(&self, hash: &[u8; 32]) -> SpResult<Vec<u8>> {
        let pkcs1 = BCRYPT_PKCS1_PADDING_INFO {
            pszAlgId: BCRYPT_SHA256_ALGORITHM,
        };
        let (padding, flags) = match self.algorithm.family() {
            SigFamily::Rsa => (
                Some(std::ptr::from_ref(&pkcs1).cast::<core::ffi::c_void>()),
                NCRYPT_PAD_PKCS1_FLAG | NCRYPT_SILENT_FLAG,
            ),
            SigFamily::Ecdsa => (None, NCRYPT_SILENT_FLAG),
        };
        let fail = |e: windows::core::Error| {
            SpError::with_detail(
                ErrorCode::EngineFailed,
                format!("NCryptSignHash: {:#010x}", e.code().0),
            )
        };
        let mut len = 0u32;
        // SAFETY: clave válida mientras viva `self`; primera llamada solo pide el tamaño.
        unsafe { NCryptSignHash(self.keyed.key, padding, hash, None, &mut len, flags) }
            .map_err(fail)?;
        let mut sig = vec![0u8; len as usize];
        // SAFETY: búfer del tamaño indicado por la llamada anterior.
        unsafe {
            NCryptSignHash(
                self.keyed.key,
                padding,
                hash,
                Some(&mut sig),
                &mut len,
                flags,
            )
        }
        .map_err(fail)?;
        sig.truncate(len as usize);
        Ok(sig)
    }
}
