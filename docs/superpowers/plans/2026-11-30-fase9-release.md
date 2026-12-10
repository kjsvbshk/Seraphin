# Fase 9 · macOS, GitHub Actions y release v1.0.0 — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Repositorio listo para ser público, la app completa también en macOS (Apple Silicon), compilación y pruebas en GitHub Actions para Windows y macOS, y un borrador de release v1.0.0 con los dos instaladores.

**Architecture:** El código pasa a ser multiplataforma con `cfg` por SO y una capa Unix en `sp-core`; los motores para mac se preparan con scripts bash propios; la firma digital pasa a Rust puro en los dos SO; HTML/EPUB → PDF en mac con WKWebView. Dos workflows: `ci.yml` (cada push) y `release.yml` (etiqueta `v*`, borrador de release).

**Inventario de partida:** `.superpowers/sdd/2026-11-30-fase9-release/inventory.md` (archivo:línea de todo lo que depende de Windows y su equivalente en mac).

**Spec:** `docs/superpowers/specs/2026-11-27-seraphin-pdf-design.md`.

## Decisiones del usuario (2026-11-30)
- Los PDF de `docs/examples` salen del repositorio y de su historial (el usuario reescribe el historial); el repo pasará a público.
- macOS completo en v1.0.0, solo Apple Silicon (arm64).
- Sin firma de código por ahora; el workflow queda preparado para añadir certificados con secretos.
- Claude puede hacer commit y push **solo** en la rama `release/v1`; `main`, etiquetas, la release y reescribir el historial son del usuario.
- El texto del spec sobre LibreOffice como respaldo de PDF → Office se puede actualizar.
- veraPDF con el Java del sistema: mejora posterior, no entra en esta fase.
- **Cambio de alcance (2026-11-30, durante la Task 3):** la v1.0.0 sale **solo para Windows**. macOS queda
  aplazado hasta que el usuario tenga un Mac: lo hecho (Tasks 1–2: compila, clippy y pruebas sin motores en
  `macos-15`) se mantiene en CI; las Tasks 4–6 y la parte mac de las Tasks 3 y 7 quedan pendientes.

## Decisiones del controlador (corregibles)
- **Firma digital en Rust puro en los dos SO** (`p12-keystore` + `ring` + `sha2` + `zeroize`): un solo camino, nada toca almacenes del sistema. Las pruebas de la Fase 8 (pyHanko, verificación CMS, PDF/A) siguen valiendo y se repiten en los dos SO.
- **LibreOffice dentro del `.app`** (como en Windows): `.dmg` de ~300 MB.
- **HTML/EPUB → PDF en mac con WKWebView** (sin red, como en Windows).
- **macOS mínimo 13** (Ventura): reglas de contenido para iframes y API de impresión disponibles.
- Límite de memoria en mac por vigilancia periódica (no es un tope duro del núcleo).
- Atajos con ⌘ en mac. Microsoft Office no existe en mac.
- Scripts de mac en bash (`scripts/mac/*.sh`), mismas versiones y SHA-256 que Windows cuando aplique.
- Versión 1.0.0 en los dos SO; borrador de release creado por CI.

## Global Constraints
- 100 % local, sin red en ejecución, en los dos SO; medir la red también en mac (en Actions).
- Licencias como en AGENTS.md; LGPL solo como biblioteca aparte; nada GPL (Poppler de LibreOffice fuera también en mac).
- Nada personal en el repositorio: ningún PDF de `docs/examples`, ni nombres de esos archivos en el código.
- Windows no puede empeorar: todo lo verificado en las fases 1–8 sigue pasando.
- Verificación según AGENTS.md; en local `-j 1`; en Actions lo que cada workflow diga.
- Git: solo la rama `release/v1` (commit y push permitidos); nunca `main`, etiquetas ni `--force`.

---

### Task 0: repositorio listo para ser público
- `docs/examples/` en `.gitignore` y fuera del índice (`git rm -r --cached` lo hace el usuario o se deja preparado); los archivos siguen en el disco del usuario.
- Las pruebas no nombran esos archivos: buscan los PDF de ejemplo en `docs/examples` (o `SP_EXAMPLES_DIR`) por características (número de páginas, tipo) o mediante un manifiesto local ignorado por git; si no hay ejemplos, se saltan con un aviso (y `SP_REQUIRE_EXAMPLES=1` lo convierte en fallo). El corpus igual.
- Revisar el resto del repositorio por datos personales (correos, nombres de equipo, rutas `C:\Users\...` en documentación y pruebas, `.claude/` y `smallpdf-analisis.md`) y proponer qué quitar.
- Actualizar el spec (LibreOffice ya no es respaldo de PDF → Office).
- Dejar escritos para el usuario los pasos para quitar `docs/examples` del historial (copia de seguridad, `git filter-repo`, push forzado) y hacer público el repo.

### Task 1: compila en macOS y CI básico
- A1–A4, A10 del inventario; Office solo en Windows; impresora HTML con `cfg` (de momento no disponible en mac); `tauri.macos.conf.json`; `about.toml` con el destino mac.
- `.github/workflows/ci.yml`: frontend + matriz windows/macos con fmt, clippy y pruebas que no necesitan motores. Push a `release/v1` y repetir hasta verde.

### Task 2: capa Unix
- C1 (TreeGuard con grupo de procesos y vigilante de memoria), A5 (rutas locales con `statfs`), A7, A8, D8, D9; pruebas Unix; Windows sin cambios.

### Task 3: motores para mac — HECHA (2026-12-09)
- `scripts/mac/fetch-{vendor,qpdf,tesseract,libheif,libreoffice,verapdf}.sh` (C2–C5c), comprobaciones `otool -L` y `codesign`; los scripts de Windows aceptan `-VcpkgRoot` para Actions; caché en CI.
- **Estado:** probados y funcionando en un Mac Apple Silicon: PDFium, qpdf, Tesseract, libheif+libde265 y veraPDF. Todo lo que descargan o compilan queda en `.mac-build/` (ignorada) y `scripts/mac/clean.sh` lo borra. Las licencias y `VERSION` de mac van a `vendor/*/licenses-macos` y `VERSION-macos` (no pisan los versionados de Windows; `tauri.macos.conf.json` los sustituye en el paquete).
- **LibreOffice 26.8.3 (aarch64):** SHA-256 corregido a `6652…5454` (verificado en los dos servidores de TDF y en la descarga). `fetch-libreoffice.sh` monta el .dmg en solo lectura (desmonta siempre, también si falla), copia con `ditto`, recorta como en Windows (sin Poppler/xpdf/pdfimport, Python, Java, ayuda, extensiones, fuentes GPL), firma ad hoc y comprueba `codesign --verify --deep --strict` y `soffice --headless --version`. 466 MB en `vendor/libreoffice/LibreOffice.app`.
- Pendiente en CI: pasos de `ci.yml`/Actions con caché de vcpkg para mac.

### Task 4: firma digital portable
- C6: `sp-sign` en Rust puro en los dos SO, misma API; pruebas de la Fase 8 en los dos SO (pyHanko y verificación CMS independiente); licencias.
- **Estado (2026-12-09):** `sp-sign` funciona en macOS; las 25 pruebas de `sp-docops/tests/digital_sign.rs` y la de `docops_commands.rs` corren en Windows y macOS (`cfg_attr(not(any(windows, target_os = "macos")), ignore)`), y la capacidad `digital_sign` se anuncia en los dos. Pendiente: repetirlas en Windows y la parte pyHanko en CI.

### Task 5: motores e integración funcionando en mac — PARCIAL (2026-12-09)
- A9, OCR/qpdf/heif/LibreOffice con los binarios de la Task 3 y `SP_REQUIRE_*=1` en verde en mac; D3–D7; `.app` con LibreOffice y firma ad-hoc; dmg.
- **Estado (2026-12-09):** con `SP_REQUIRE_QPDF/TESSERACT/VERAPDF/LIBREOFFICE=1`: fmt y clippy `--workspace --all-targets -D warnings` limpios; `cargo test --workspace`: 1297 pasan, 0 fallan, 6 ignoradas (corpus lento, redacción larga de 1 GB, 2 de rutas `\\?\` de Windows, 1 doctest, y 1 de PDFium-mac con campo girado 180° pendiente de investigar). `sp-office` ejecuta LibreOffice real en mac (27 pruebas del motor, no_network, bundled). `.app` de 513 MiB con pdfium/qpdf/tesseract/libheif/LibreOffice, firma ad hoc, construido SIN `--ignore-version-mismatches` (Tauri 2.13.0 en Rust y npm). Quedan: dmg, y lo que depende de una impresora HTML (Task 6). Nota: Tauri copia `LibreOffice.app` como recurso aplanando 5 enlaces simbólicos y 4 carpetas vacías, así que el sello propio de ese `.app` anidado no valida (`codesign --verify` sobre él), aunque el `.app` externo sí y `soffice` convierte desde el bundle.

### Task 6: HTML/EPUB → PDF en mac — HECHA (2026-12-09)
- C5e con WKWebView, sin red, pruebas de `print_html` en mac.
- **Estado:** `app/src-tauri/src/print_to_pdf_mac.rs` (`WkWebViewPrinter`, registrado en `lib.rs` solo en macOS). Ventana oculta `print-<n>` sin capability; `loadFileURL:allowingReadAccessToURL:` limitado a la carpeta del HTML; `WKContentRuleList` (bloquea todo salvo `file:`/`data:`/`blob:`/`about:`, y `file:` en marcos; compilada en un temporal propio, falla cerrado); delegado de navegación que solo admite la primera navegación y desactiva el JavaScript; impresión con `printOperationWithPrintInfo:` + `NSPrintSaveJob` (A4, 1 cm, sin diálogos) vía `runOperationModalForWindow:` (el `runOperation` síncrono se cuelga en el hilo principal). Pruebas en `app/src-tauri/tests/print_html_mac.rs` (`harness = false`: el bucle de Tauri debe ocupar el hilo principal), con cebo `TcpListener` a 0 conexiones y EPUB de extremo a extremo.
- **LibreOffice anidado:** `fetch-libreoffice.sh` borra los 5 enlaces simbólicos al recortar (Tauri los aplana al copiar el recurso y rompía el sello del `.app` anidado); ambos sellos validan con `codesign --verify --deep --strict`.
- **Arranque del `.app` empaquetado:** con firma ad hoc el runtime reforzado impedía cargar `libpdfium.dylib` («different Team IDs»); `tauri.macos.conf.json` fija `hardenedRuntime: false` (volver a activarlo al firmar con Developer ID). `.dmg` de 174,5 MiB (183 010 244 bytes), construido con `CI=true` (sin el AppleScript del Finder). Arranca sin errores y sin sockets de red.
- **Queda para la Task 7 y más allá:** firma con certificado de Apple (Developer ID) y notarización (hoy ad hoc), CI de release para mac (`release.yml`, caché de vcpkg), y probar en un Mac real con macOS 13.

### Task 7: release
- `release.yml` (borrador en etiqueta `v*`, comprobación de versión, SHA256SUMS, artefactos), versión 1.0.0, README (instalar sin firma en los dos SO, límites de mac, `$TMPDIR`, permisos de carpetas), licencias, lista de pruebas manuales en un Mac real. Un ensayo con una etiqueta de prueba en la rama de trabajo (sin publicar) si el usuario lo permite; si no, `workflow_dispatch`.
