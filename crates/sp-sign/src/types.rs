//! Tipos públicos de la firma, comunes a todos los sistemas.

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
