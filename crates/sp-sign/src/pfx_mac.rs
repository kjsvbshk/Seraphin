//! Lectura del `.pfx` en memoria y firma con su clave en macOS, con crates Rust puros
//! (RustCrypto). Equivalente al `pfx.rs` de Windows: misma API y mismos errores.
//!
//! El `.pfx` se abre con `p12-keystore` sin tocar el llavero ni escribir nada en disco. La
//! contraseña y el contenido del archivo se copian solo a búferes que se borran al terminar y
//! nunca aparecen en errores ni en `Debug`. La clave privada vive en un tipo de RustCrypto que se
//! borra al soltarse (`ZeroizeOnDrop`).

use std::fmt;
use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use p12_keystore::Pkcs12Archive;
use p12_keystore::error::Error as P12Error;
use rsa::pkcs8::{DecodePrivateKey, EncodePublicKey};
use rsa::signature::hazmat::PrehashSigner;
use sha2::Sha256;
use sp_core::{ErrorCode, SpError, SpResult};
use zeroize::Zeroizing;

use crate::cert::{self, CertView};
use crate::cms::{self, SigFamily};
use crate::der::{self, BIT_STRING, SEQUENCE, children, ctx};
use crate::hash::sha256;
use crate::password::Password;
use crate::types::{KeyAlgorithm, PurposeNotice, ValidityNotice};

/// Tamaño máximo de un `.pfx` (los reales ocupan unos pocos KB).
const MAX_PFX_BYTES: u64 = 1 << 20;
/// RSA de menos bits se rechaza por débil.
const MIN_RSA_BITS: u32 = 2048;

impl KeyAlgorithm {
    fn family(self) -> SigFamily {
        match self {
            Self::Rsa { .. } => SigFamily::Rsa,
            Self::EcdsaP256 | Self::EcdsaP384 => SigFamily::Ecdsa,
        }
    }
}

/// Clave privada del certificado; cada variante se borra al soltarse.
enum PrivateKey {
    Rsa(rsa::pkcs1v15::SigningKey<Sha256>),
    P256(p256::ecdsa::SigningKey),
    P384(p384::ecdsa::SigningKey),
}

impl PrivateKey {
    /// Clave a partir de un PKCS#8; `None` si no es RSA ni ECDSA P-256/P-384.
    fn from_pkcs8(der: &[u8]) -> Option<Self> {
        if let Ok(k) = rsa::PrivateKey::from_pkcs8_der(der) {
            return Some(Self::Rsa(rsa::pkcs1v15::SigningKey::<Sha256>::new(k)));
        }
        if let Ok(k) = p256::ecdsa::SigningKey::from_pkcs8_der(der) {
            return Some(Self::P256(k));
        }
        p384::ecdsa::SigningKey::from_pkcs8_der(der)
            .ok()
            .map(Self::P384)
    }

    /// Bits de la clave pública (`subjectPublicKey`), para emparejarla con su certificado.
    fn public_key_bits(&self) -> Option<Vec<u8>> {
        let spki = match self {
            Self::Rsa(k) => rsa::signature::Keypair::verifying_key(k)
                .to_public_key_der()
                .ok()?
                .into_vec(),
            Self::P256(k) => k.verifying_key().to_public_key_der().ok()?.into_vec(),
            Self::P384(k) => k.verifying_key().to_public_key_der().ok()?.into_vec(),
        };
        spki_key_bits(&spki).map(<[u8]>::to_vec)
    }
}

/// Contenido del `BIT_STRING` de una `SubjectPublicKeyInfo`.
fn spki_key_bits(spki: &[u8]) -> Option<&[u8]> {
    let (seq, _) = der::read(spki)?;
    let kids = children(seq.content)?;
    kids.get(1)
        .filter(|t| t.tag == BIT_STRING)
        .map(|t| t.content)
}

/// Certificado del `.pfx` abierto con su clave privada en memoria; `Drop` borra la clave.
pub struct Signer {
    key: PrivateKey,
    cert_der: Vec<u8>,
    chain: Vec<Vec<u8>>,
    subject: String,
    algorithm: KeyAlgorithm,
    notice: Option<ValidityNotice>,
    purpose: Option<PurposeNotice>,
    max_len: usize,
}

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
fn read_pfx(path: &Path) -> SpResult<Zeroizing<Vec<u8>>> {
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
    let mut buf = Zeroizing::new(Vec::with_capacity(md.len() as usize + 1));
    std::fs::File::open(&canon)?
        .take(MAX_PFX_BYTES + 1)
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_PFX_BYTES {
        return Err(SpError::new(ErrorCode::TooLarge));
    }
    Ok(buf)
}

/// Abre el PKCS#12; contraseña incorrecta y archivo dañado se distinguen por el error.
fn import(bytes: &[u8], password: &str) -> SpResult<Pkcs12Archive> {
    // Un PKCS#12 empieza por una SEQUENCE; si no, ni se intenta.
    if der::read(bytes).is_none_or(|(t, _)| t.tag != SEQUENCE) {
        return Err(corrupt());
    }
    Pkcs12Archive::from_pkcs12(bytes, password).map_err(|e| match e {
        // La comprobación del MAC o el relleno del descifrado fallan con otra contraseña.
        P12Error::MacError(_) | P12Error::UnpadError | P12Error::Pkcs5Error(_) => {
            SpError::with_user_detail(
                ErrorCode::Password,
                "La contraseña del certificado no es correcta.",
            )
        }
        // Mensaje fijo para la interfaz: el detalle del error no aporta al usuario.
        _ => corrupt(),
    })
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

/// Cadena de texto de un valor de `AttributeTypeAndValue` (UTF8, Printable, IA5, Teletex o BMP).
fn directory_string(tag: u8, content: &[u8]) -> Option<String> {
    match tag {
        0x0C | 0x13 | 0x16 => std::str::from_utf8(content).ok().map(str::to_owned),
        0x14 => Some(content.iter().map(|b| char::from(*b)).collect()),
        0x1E => {
            if !content.len().is_multiple_of(2) {
                return None;
            }
            let units: Vec<u16> = content
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&units).ok()
        }
        _ => None,
    }
}

/// Nombre para mostrar del titular, como `CERT_NAME_SIMPLE_DISPLAY_TYPE`: CN, si no OU, O o
/// correo. Vacío si el nombre no trae ninguno.
fn subject_display(subject: &[u8]) -> String {
    const OID_CN: &[u64] = &[2, 5, 4, 3];
    const OID_OU: &[u64] = &[2, 5, 4, 11];
    const OID_O: &[u64] = &[2, 5, 4, 10];
    const OID_EMAIL: &[u64] = &[1, 2, 840, 113_549, 1, 9, 1];
    let Some((name, _)) = der::read(subject) else {
        return String::new();
    };
    let mut attrs: Vec<(&[u8], String)> = Vec::new();
    for rdn in children(name.content).unwrap_or_default() {
        for atv in children(rdn.content).unwrap_or_default() {
            let kids = children(atv.content).unwrap_or_default();
            if let [oid, value] = kids.as_slice()
                && let Some(text) = directory_string(value.tag, value.content)
            {
                attrs.push((oid.raw, text));
            }
        }
    }
    for wanted in [OID_CN, OID_OU, OID_O, OID_EMAIL] {
        let enc = der::oid(wanted);
        if let Some((_, text)) = attrs.iter().find(|(o, _)| *o == enc.as_slice()) {
            return text.clone();
        }
    }
    String::new()
}

/// Días desde 1970-01-01 de una fecha civil (algoritmo de Howard Hinnant).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `UTCTime` o `GeneralizedTime` (en Zulu) a segundos desde 1970.
fn parse_time(tag: u8, content: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(content).ok()?.strip_suffix('Z')?;
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let num = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (year, rest) = match tag {
        0x17 => {
            let yy = num(0, 2)?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, 2)
        }
        0x18 => (num(0, 4)?, 4),
        _ => return None,
    };
    let (mo, d, h, mi) = (
        num(rest, rest + 2)?,
        num(rest + 2, rest + 4)?,
        num(rest + 4, rest + 6)?,
        num(rest + 6, rest + 8)?,
    );
    let sec = if s.len() >= rest + 10 {
        num(rest + 8, rest + 10)?
    } else {
        0
    };
    Some(days_from_civil(year, mo, d) * 86_400 + h * 3_600 + mi * 60 + sec)
}

/// Aviso de validez del certificado respecto a la hora actual.
fn validity_notice(cert_der: &[u8]) -> SpResult<Option<ValidityNotice>> {
    let (cert, _) = der::read(cert_der).ok_or_else(cert::bad_cert)?;
    let top = children(cert.content).ok_or_else(cert::bad_cert)?;
    let tbs = top.first().ok_or_else(cert::bad_cert)?;
    let f = children(tbs.content).ok_or_else(cert::bad_cert)?;
    let off = usize::from(f.first().is_some_and(|t| t.tag == ctx(0)));
    let validity = f.get(off + 3).ok_or_else(cert::bad_cert)?;
    let times = children(validity.content).ok_or_else(cert::bad_cert)?;
    let [nb, na] = times.as_slice() else {
        return Err(cert::bad_cert());
    };
    let not_before = parse_time(nb.tag, nb.content).ok_or_else(cert::bad_cert)?;
    let not_after = parse_time(na.tag, na.content).ok_or_else(cert::bad_cert)?;
    let now = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    )
    .unwrap_or(i64::MAX);
    Ok(if now < not_before {
        Some(ValidityNotice::NotYetValid)
    } else if now > not_after {
        Some(ValidityNotice::Expired)
    } else {
        None
    })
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
        let bytes = read_pfx(pfx)?;
        let archive = import(&bytes, password.as_str());
        drop(password);
        drop(bytes);
        let archive = archive?;

        // Todos los certificados del .pfx y los que tienen clave privada (candidatos).
        let all: Vec<Vec<u8>> = archive
            .certs
            .iter()
            .map(|c| c.cert.as_der().to_vec())
            .collect();
        let mut unknown_key = false;
        let mut keys: Vec<(PrivateKey, Vec<u8>)> = Vec::new();
        for bag in &archive.keys {
            match PrivateKey::from_pkcs8(bag.key.as_der()) {
                Some(k) => {
                    if let Some(bits) = k.public_key_bits() {
                        keys.push((k, bits));
                    }
                }
                None => unknown_key = true,
            }
        }
        drop(archive);
        let mut candidates: Vec<(PrivateKey, usize)> = Vec::new();
        for (key, bits) in keys {
            let found = all.iter().position(|c| {
                CertView::parse(c)
                    .ok()
                    .and_then(|v| spki_key_bits(v.spki.raw).map(<[u8]>::to_vec))
                    .is_some_and(|b| b == bits)
            });
            if let Some(i) = found {
                candidates.push((key, i));
            }
        }
        if candidates.is_empty() {
            return Err(if unknown_key {
                unsupported(
                    "El tipo de clave del certificado no está soportado (usa RSA o ECDSA P-256/P-384).",
                )
            } else {
                unsupported(
                    "El certificado no incluye la clave privada; vuelve a exportarlo con la clave.",
                )
            });
        }
        let ders: Vec<&[u8]> = candidates.iter().map(|(_, i)| all[*i].as_slice()).collect();
        let pick = cert::choose_signer(&ders).ok_or_else(cert::bad_cert)?;
        drop(ders);
        let (key, index) = candidates.swap_remove(pick);
        drop(candidates); // borra las demás claves

        let cert_der = all[index].clone();
        let view = CertView::parse(&cert_der)?;
        if !view.can_sign() {
            return Err(unsupported(
                "Este certificado no permite firmar documentos (su uso de clave no incluye la firma digital).",
            ));
        }
        let purpose = (!view.has_document_purpose()).then_some(PurposeNotice::NotForDocuments);
        let algorithm = key_algorithm(&view)?;
        let notice = validity_notice(&cert_der)?;
        let subject = subject_display(view.subject);
        let chain = cert::build_chain(&cert_der, &all);

        let mut signer = Signer {
            key,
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
    /// [`ErrorCode::EngineFailed`] si no se puede firmar con la clave.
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

    /// Firma el resumen: PKCS#1 v1.5 (RSA) o `r || s` (ECDSA).
    fn sign_hash(&self, hash: &[u8; 32]) -> SpResult<Vec<u8>> {
        let fail =
            || SpError::with_detail(ErrorCode::EngineFailed, "no se pudo firmar con la clave");
        match &self.key {
            PrivateKey::Rsa(k) => k
                .sign_prehash(hash)
                .map(|s| rsa::signature::SignatureEncoding::to_vec(&s))
                .map_err(|_| fail()),
            PrivateKey::P256(k) => {
                let s: p256::ecdsa::Signature = k.sign_prehash(hash).map_err(|_| fail())?;
                Ok(s.to_bytes().to_vec())
            }
            PrivateKey::P384(k) => {
                let s: p384::ecdsa::Signature = k.sign_prehash(hash).map_err(|_| fail())?;
                Ok(s.to_bytes().to_vec())
            }
        }
    }
}
