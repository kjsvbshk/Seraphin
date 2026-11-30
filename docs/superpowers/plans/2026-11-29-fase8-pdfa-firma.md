# Fase 8 · PDF/A y firma digital — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Convertir un PDF a PDF/A-2b y firmarlo digitalmente con el certificado `.pfx` del usuario (PAdES), en local y sin tocar el original.

**Architecture:** Dos operaciones nuevas en `sp-docops` y la herramienta de tarea `docops`. PDF/A: se analiza el documento, se incrustan las fuentes que falten, se añaden XMP con identificación PDF/A y un `OutputIntent` sRGB, y se quita lo prohibido; veraPDF lo valida en las pruebas. Firma: crate nuevo `sp-sign` que lee el `.pfx` con la API criptográfica de Windows (sin guardar nada en los almacenes del sistema), construye una firma CMS desacoplada PAdES B-B y la escribe como **actualización incremental**, de modo que el contenido original queda byte a byte delante.

**Tech Stack:** qpdf 12.4.2, lopdf 0.47, crate `windows` (ya en el árbol; CNG/CryptoAPI), Rust, Tauri 2, React; veraPDF (MPL-2.0, solo pruebas, Java ya instalado en el equipo).

**Spec:** `docs/superpowers/specs/2026-11-27-seraphin-pdf-design.md` (§6 Convertir «PDF a PDF/A», Firmar; §9 «La firma digital con certificado va en una fase posterior»).

## Global Constraints

- 100 % local, sin red en ejecución: **sin sello de tiempo ni comprobación de revocación** (necesitarían internet).
- Nunca modificar ni sobrescribir archivos del usuario: `TempWorkspace` y `create_output`. Con error o cancelación no queda ningún archivo nuevo.
- La contraseña del `.pfx` y la clave privada nunca van a logs, errores, `Debug`, línea de órdenes ni disco; el certificado **no se instala** en ningún almacén de Windows (importación efímera, sin persistir la clave) y se libera al terminar.
- Rutas validadas en Rust (también la del `.pfx`); capabilities mínimas.
- Interfaz en español con tuteo, solo tokens Seraphin, manejable con teclado; estados vacío, cargando, éxito y error.
- Verificación según AGENTS.md; `-j 1`, pruebas con `--test-threads=2` (`sp-docops` con 1). Sin git que escriba. LF. `docs/examples/` no se modifica.
- Licencias: veraPDF solo en pruebas, no se distribuye; fuentes incrustadas desde el sistema o desde las que ya trae el paquete; documentarlo en `THIRD_PARTY_LICENSES.md` si se añade algún recurso.

## Decisiones (corregibles)

- **PDF/A-2b** (el nivel que pide el spec). Si el documento no se puede llevar a 2b con seguridad (fuente que no se puede incrustar, XFA dinámico, cifrado) se rechaza diciendo por qué; no se entrega un PDF que diga ser PDF/A sin serlo.
- Fuentes no incrustadas: las 14 estándar con las de métricas compatibles que haya en el equipo o en el paquete (Liberation, Arial/Times/Courier de Windows); el resto, la del sistema con el mismo nombre si su licencia (`fsType`) permite incrustarla.
- PDF cifrado: se pide desbloquearlo antes (PDF/A no admite cifrado).
- **Firma PAdES B-B**: atributo `signing-certificate-v2`, hora en `/M` del diccionario de firma, SHA-256; claves RSA y ECDSA. Visible (recuadro colocado con el editor, con nombre del firmante y fecha, opcionalmente la imagen de firma de la Fase 7) o invisible.
- Un PDF ya firmado se puede volver a firmar (la actualización incremental conserva las firmas anteriores). Un PDF cifrado se rechaza para firmar en esta fase.
- Sufijos: `-pdfa`, `-firmado-digital`.

## Review Focus

1. Un PDF «convertido» que veraPDF no valide como PDF/A-2b: nunca se entrega como tal.
2. La firma: los bytes del original siguen intactos delante; `ByteRange` cubre todo salvo `Contents`; la firma se verifica con la API de Windows y en Acrobat; una segunda firma no invalida la primera.
3. `.pfx` con contraseña errónea, sin clave privada, caducado, con cadena intermedia, ECDSA, contraseña con acentos: mensajes claros y nada guardado en el sistema.
4. Documentos con xref en flujo, actualizaciones incrementales previas o reparados: la actualización incremental es válida (qpdf `--check` y PDFium la abren).
5. Fuentes Type 3, CID sin `ToUnicode`, transparencias, imágenes CMYK, anotaciones sin apariencia: PDF/A válido o rechazo con motivo.

---

### Task 1: PDF/A-2b

**Files:** Create `crates/sp-docops/src/pdfa/{mod.rs,analyze.rs,fonts.rs,xmp.rs,icc.rs}`, `tests/pdfa.rs`, `scripts/fetch-verapdf.ps1` (descarga a una carpeta de herramientas de desarrollo, versión y SHA-256 fijados, nunca al paquete). Modify `op.rs`, `lib.rs`, `app/src-tauri/src/docops.rs`.

**Interfaces — Produces:** `DocOp::PdfA` (sin opciones), sufijo `-pdfa`; `SP_REQUIRE_VERAPDF=1` convierte en fallo la ausencia de veraPDF en las pruebas.
- Perfil sRGB generado o incluido con licencia que permita distribuirlo.
- Quita JavaScript, acciones de lanzamiento, `EmbeddedFiles` no conformes, transparencia no permitida en 2b no aplica (2b la admite); da apariencia a las anotaciones que no la tengan (o las quita con aviso); fija `/ID` y la versión.
- Antes de entregar, una comprobación propia de los requisitos que se pueden mirar sin veraPDF (fuentes incrustadas, OutputIntent, XMP coherente con Info, sin cifrado).

- [ ] Tests (rojo primero), validados con veraPDF: los PDF de `docs/examples` (copias) y del corpus; Review Focus 5; fuente no incrustable → rechazo; cifrado → rechazo; un PDF ya PDF/A-2b no empeora.

### Task 2: firma CMS con el `.pfx` (crate `sp-sign`)

**Files:** Create `crates/sp-sign/{Cargo.toml,src/{lib.rs,pfx.rs,cms.rs}}`, `tests/`, fixtures de certificados de prueba generados (documentados en `tests/fixtures/README.md`).

**Interfaces — Produces:**
```rust
pub struct Signer { /* clave efímera; Drop la libera */ }
impl Signer {
    pub fn open(pfx: &Path, password: &str) -> SpResult<Signer>;   // Password, Unsupported (sin clave, caducado con aviso)
    pub fn subject_name(&self) -> String;
    pub fn sign_detached(&self, digest_sha256: &[u8; 32]) -> SpResult<Vec<u8>>; // CMS DER PAdES B-B
}
```
- Importación sin persistir la clave ni tocar almacenes; prueba que comprueba que el almacén del usuario no cambia.

- [ ] Tests: RSA 2048/4096, ECDSA P-256, cadena con intermedio, contraseña errónea, sin clave privada, caducado, acentos en la contraseña, verificación con `CryptVerifyDetachedMessageSignature`.

### Task 3: escribir la firma en el PDF (actualización incremental)

**Files:** Create `crates/sp-docops/src/sign/{mod.rs,incremental.rs,appearance.rs}`, `tests/digital_sign.rs`. Modify `op.rs`, `lib.rs`.

**Interfaces — Produces:** `DocOp::DigitalSign { field: Option<Placed>, reason: Option<String>, location: Option<String> }` con `Request` ampliado con el `.pfx` y su contraseña; sufijo `-firmado-digital`.
- Copia el original byte a byte y añade la sección incremental (con xref en flujo si el original la usa), el campo de firma, su widget con apariencia y el diccionario `/Sig` con `/ByteRange` y `/Contents` reservado; calcula el resumen y rellena.
- Comprobación antes de entregar: el prefijo coincide con el original, qpdf `--check` limpio, PDFium abre y ve la firma, la firma verifica.

- [ ] Tests: Review Focus 2 y 4, firma visible en página girada, segunda firma, PDF/A firmado sigue validando con veraPDF.

### Task 4: pantallas y adaptador

**Files:** Create `app/src/features/editor/DigitalSignScreen.tsx`, `app/src/features/docops/PdfAScreen.tsx` y pruebas. Modify `docops.rs` (entradas `[pdf, pfx]`, contraseña del certificado con el mismo trato que las demás), `tools.ts`, nav, `App.tsx`, `jobs/store.ts` (borrar `pfx_password`).
- «PDF a PDF/A» disponible en Convertir; «Firmar con certificado» en Firmar y seguridad (la Fase 7 ya tiene «Firmar»).
- La pantalla dice qué es y qué no es la firma: sin sello de tiempo ni comprobación de revocación (sin internet); un lector puede mostrarla como «identidad no verificada» si el certificado no es de una autoridad de confianza.

- [ ] Tests (vitest y Rust): payloads, contraseña nunca retenida, `.pfx` validado en Rust, rechazos.

### Task 5: cierre de fase y del proyecto

- Como los cierres anteriores (verificación completa con poca memoria, corpus, `tauri build`, paquete, app release de punta a punta, red), README, licencias, índice y lista de pruebas manuales; además, un resumen final de todas las decisiones tomadas en las fases 1–8 con su coste si fueran erróneas.
