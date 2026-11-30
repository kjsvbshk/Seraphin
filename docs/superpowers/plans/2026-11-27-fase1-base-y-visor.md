# Seraphin PDF · Fase 1 — Base, visor diario e imágenes ↔ PDF — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Una app Tauri 2 instalable con identidad Seraphin que abre PDFs como visor predeterminado (pestañas, documentos grandes, una sola instancia, «Abrir con») y convierte imágenes ↔ PDF mediante una cola de tareas y una capa de motores intercambiables.

**Architecture:** Workspace Cargo con crates de dominio puros (`sp-core`, `sp-pdf`, `sp-convert`) que no dependen de Tauri; el crate binario `app/src-tauri` solo traduce comandos/eventos. La interfaz es React + TypeScript + Tailwind v4 con los tokens Seraphin. PDFium (binario precompilado) hace todo el trabajo PDF.

**Tech Stack:** Rust 1.100 (MSVC), Tauri 2, pdfium-render + pdfium.dll (bblanchon/pdfium-binaries), image, tokio, thiserror, serde, uuid; React 19, Vite, TypeScript, Tailwind v4, lucide-react, zustand, vitest.

**Spec:** `docs/superpowers/specs/2026-11-27-seraphin-pdf-design.md`

## Global Constraints

- Windows 11 x64; instalador NSIS (`.exe`). 100 % local: ninguna petición de red en tiempo de ejecución, sin telemetría.
- Licencias permitidas: MIT, Apache-2.0, BSD, MPL-2.0, y LGPL solo como DLL aparte. Prohibido AGPL/GPL (MuPDF, Ghostscript, Poppler, iText, pdf2docx, OCRmyPDF).
- Los archivos del usuario nunca se modifican: siempre se escribe un archivo nuevo; nunca se sobrescribe uno existente.
- Salida por defecto junto al original con sufijo (`informe-convertido.docx`); si existe, `informe-convertido (2).docx`, etc.
- Interfaz en español, tuteo. Identidad: skills `seraphin-marca` y `seraphin-interfaz` (tokens en `.claude/skills/seraphin-marca/tokens.css`). Tema oscuro por defecto + tema claro.
- Favicons/isotipo: `seraphin-favicon/` (no redibujar).
- Mensajes de error en español, uno por `ErrorCode`.
- Reglas permanentes en `AGENTS.md` (orden de prioridad, qué skill cargar por tarea). Cada tarea termina con `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `pnpm -C app typecheck` limpios además de sus tests. TypeScript `strict`.
- Seguridad Tauri (`tauri-security`): capabilities mínimas por ventana; toda ruta recibida por IPC se canonicaliza y valida en Rust; CSP sin orígenes remotos; sin red en tiempo de ejecución.

## Review Focus

1. **PDF protegido con contraseña** abierto desde el Explorador → el visor pide la contraseña en la pestaña (no falla en silencio); contraseña incorrecta → mensaje y nuevo intento. Test en Task 4 y Task 8.
2. **PDF dañado o que no es PDF** (`.pdf` renombrado) → pestaña con error `CorruptPdf`, la app no se cae. Test en Task 4.
3. **Abrir el mismo archivo dos veces / doble clic con la app ya abierta** → enfoca la ventana existente y activa la pestaña ya abierta en vez de duplicarla. Test en Task 10.
4. **Nombre de salida ya existente o ruta con acentos/espacios** (`C:\Users\…\Tesis final (v2).pdf`) → se crea `… (2)` y nada se sobrescribe. Test en Task 2.
5. **Documento grande (tesis de 107 páginas) en el visor** → primera página visible en < 1,5 s y memoria acotada (solo se renderizan páginas visibles + caché LRU). Test en Task 8.

---

## Estructura de archivos

```
seraphin/
  Cargo.toml                      workspace: crates/*, app/src-tauri
  rust-toolchain.toml             stable-x86_64-pc-windows-msvc
  scripts/fetch-pdfium.ps1        descarga pdfium.dll fijada a una versión → vendor/pdfium/
  vendor/pdfium/                  (ignorado en git salvo LICENSE)
  crates/
    sp-core/src/{lib,error,paths,workspace,cancel,jobs}.rs
    sp-pdf/src/{lib,service,render,create}.rs
    sp-convert/src/{lib,format,engine,registry,validate}.rs
    sp-convert/src/engines/image.rs
  app/
    package.json, vite.config.ts, index.html, tsconfig.json
    src/styles/tokens.css         copia de .claude/skills/seraphin-marca/tokens.css (+ fuentes locales)
    src/ipc/{client.ts,types.ts}  envoltorio tipado de invoke/listen
    src/ui/                       componentes Seraphin (Button, Card, Segmented, Field, Switch, Tabs)
    src/features/viewer/          pestañas, lista virtual de páginas, zoom, contraseña
    src/features/home/            inicio por categorías, arrastrar y soltar
    src/features/jobs/            panel de tareas
    src/features/images/          pantallas Imágenes → PDF y PDF → imagen
    src-tauri/src/{main,commands,events,protocol,instance}.rs
    src-tauri/tauri.conf.json
  tests/fixtures/                 protegido-123.pdf, no-es-pdf.pdf, img/*.{jpg,png,gif,bmp,tif,webp}
```

Fuentes: Archivo, Inter, Playfair Display, Space Mono **empaquetadas** como woff2 en `app/src/assets/fonts/` (nada de Google Fonts en tiempo de ejecución: sería tráfico de red).

---

### Task 1: Arranque del repositorio y app vacía con identidad

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `.gitignore`, `app/` (plantilla `create-tauri-app` React+TS+pnpm), `app/src/styles/tokens.css`, `app/src/ui/AppHeader.tsx`, `app/src/ui/AppHeader.test.tsx`
- Modify: `app/src-tauri/tauri.conf.json` (productName `Seraphin PDF`, identifier `com.seraphin.pdf`, iconos desde `seraphin-favicon/icon-512.png` vía `pnpm tauri icon`)

**Interfaces:**
- Produces: workspace compilable; `pnpm -C app test` y `cargo test --workspace` funcionan; componente `AppHeader` (isotipo 24 px `rounded-[5px]`, «Seraphin» crema, subtítulo «PDF»).

- [ ] **Step 1:** El repositorio git ya existe. Añadir `.gitignore` (target/, node_modules/, vendor/*/bin, vendor/libreoffice/, dist/) y commit del estado actual (skills, `skills-lock.json`, `AGENTS.md`, `CLAUDE.md`, favicons, docs). Configurar `[workspace.lints]` con `clippy::unwrap_used = "warn"` y `tsconfig` con `"strict": true`.
- [ ] **Step 2:** Generar la app con `pnpm create tauri-app app --template react-ts --manager pnpm`; añadir `app/src-tauri` al workspace raíz; instalar `tailwindcss @tailwindcss/vite lucide-react zustand vitest @testing-library/react jsdom`.
- [ ] **Step 3: Test que falla** — `AppHeader.test.tsx`: renderiza y espera `getByText("Seraphin")` y `getByText("PDF")`, y que el `<img>` tenga `src` del isotipo; el botón de tema (sol/luna) alterna `document.documentElement.dataset.theme` entre ausente (oscuro) y `"light"`, y la elección se guarda en `localStorage["sp-theme"]` y se restaura al montar.
- [ ] **Step 4:** `pnpm -C app vitest run` → FAIL (no existe `AppHeader`).
- [ ] **Step 5:** Copiar `tokens.css` (con `@font-face` locales), implementar `AppHeader` con la receta de cabecera de `seraphin-interfaz`; `App.tsx` = layout raíz `flex h-screen w-screen flex-col overflow-hidden bg-app-bg text-app-text`.
- [ ] **Step 6:** `pnpm -C app vitest run` → PASS; `pnpm -C app tauri dev` abre la ventana oscura con la cabecera.
- [ ] **Step 7:** Commit `feat: esqueleto Tauri con identidad Seraphin`.

### Task 2: `sp-core` — errores, rutas de salida, espacio temporal, cancelación

**Files:**
- Create: `crates/sp-core/src/{lib,error,paths,workspace,cancel}.rs`, `crates/sp-core/tests/paths.rs`

**Interfaces:**
- Produces:
  - `enum ErrorCode { Password, CorruptPdf, NoPages, NoText, NothingToExtract, TooLarge, Unsupported, EngineUnavailable, EngineFailed, Timeout, Cancelled, InvalidOutput, Io }` (serde `snake_case`)
  - `struct SpError { pub code: ErrorCode, pub detail: Option<String> }` con `fn message_es(&self) -> &'static str` y `type SpResult<T> = Result<T, SpError>`
  - `enum OutputTarget { NextToInput, Folder(PathBuf) }`
  - `fn output_path(input: &Path, suffix: &str, ext: &str, target: &OutputTarget) -> PathBuf`
  - `struct TempWorkspace` — `fn new(prefix: &str) -> SpResult<Self>`, `fn path(&self) -> &Path`; borra la carpeta en `Drop`
  - `#[derive(Clone)] struct CancelToken` — `new()`, `cancel()`, `is_cancelled() -> bool`, `check() -> SpResult<()>` (devuelve `Cancelled`)

- [ ] **Step 1: Tests que fallan** (`tests/paths.rs`):
  - `output_path(Path::new(r"C:\d\Tesis final (v2).pdf"), "-convertido", "docx", &NextToInput)` == `C:\d\Tesis final (v2)-convertido.docx`
  - si ese archivo existe (crearlo en un tempdir) → `…-convertido (2).docx`; si existen (2) y (3) → `(4)`
  - `Folder(dir)` coloca el archivo en `dir` con el mismo nombre
  - `TempWorkspace` existe dentro del scope y no existe tras `drop`
  - `CancelToken::check()` → `Ok` antes y `Err(Cancelled)` después de `cancel()`
  - `message_es` no devuelve cadena vacía para ninguna variante (iterar con `strum::EnumIter`)
- [ ] **Step 2:** `cargo test -p sp-core` → FAIL.
- [ ] **Step 3:** Implementar. Textos de `message_es` (exactos): Password «Este PDF está protegido con contraseña.», CorruptPdf «El archivo está dañado o no es un PDF válido.», NoPages «El PDF no tiene páginas.», NoText «El PDF no tiene texto seleccionable; prueba con OCR.», NothingToExtract «Este PDF no tiene imágenes incrustadas.», TooLarge «El archivo es demasiado grande.», Unsupported «Este formato no está soportado.», EngineUnavailable «El motor de conversión no está disponible.», EngineFailed «La conversión falló.», Timeout «La conversión tardó demasiado y se detuvo.», Cancelled «Cancelado.», InvalidOutput «El resultado no es válido; no se ha guardado.», Io «No se pudo leer o escribir el archivo.»
- [ ] **Step 4:** `cargo test -p sp-core` → PASS.
- [ ] **Step 5:** Commit `feat(sp-core): errores, rutas de salida y temporales`.

### Task 3: `sp-core` — cola de tareas

**Files:**
- Create: `crates/sp-core/src/jobs.rs`, `crates/sp-core/tests/jobs.rs`

**Interfaces:**
- Consumes: `SpError`, `CancelToken` (Task 2)
- Produces:
  - `struct JobId(Uuid)` (serde como string)
  - `struct JobSpec { pub tool: String, pub inputs: Vec<PathBuf>, pub options: serde_json::Value, pub output: OutputTarget }`
  - `struct JobCtx { pub cancel: CancelToken, progress: … }` con `fn progress(&self, fraction: f32, stage: &str)`
  - `struct JobOutcome { pub outputs: Vec<PathBuf>, pub engine: Option<String> }`
  - `trait JobRunner: Send + Sync { fn run(&self, spec: &JobSpec, ctx: &JobCtx) -> SpResult<JobOutcome>; }`
  - `enum JobEvent { Queued{id}, Progress{id, fraction, stage}, Done{id, outcome}, Failed{id, error: SpError}, Cancelled{id} }` (serde, tag `kind`)
  - `struct JobQueue` — `fn new(workers: usize, runner: Arc<dyn JobRunner>) -> Self`, `fn submit(&self, spec: JobSpec) -> JobId`, `fn cancel(&self, id: &JobId)`, `fn subscribe(&self) -> tokio::sync::broadcast::Receiver<JobEvent>`

- [ ] **Step 1: Tests que fallan** con un `FakeRunner` configurable:
  - `submit` emite `Queued` y luego `Done` con las salidas del runner
  - progresos llegan en orden y `fraction` se limita a `[0,1]`
  - runner que devuelve `Err(CorruptPdf)` → evento `Failed` con ese código
  - `cancel` durante la ejecución → el runner ve `is_cancelled()` y se emite `Cancelled` (no `Failed`)
  - `cancel` de una tarea aún en cola → `Cancelled` sin llegar a ejecutarse
  - con `workers = 2` y 5 tareas lentas, nunca hay más de 2 ejecutándose a la vez
  - un runner que entra en pánico → `Failed{EngineFailed}` y la cola sigue funcionando
- [ ] **Step 2:** `cargo test -p sp-core --test jobs` → FAIL.
- [ ] **Step 3:** Implementar con `tokio` (runtime multihilo) + `spawn_blocking` por tarea y un `Semaphore(workers)`; `catch_unwind` alrededor de `run`.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(sp-core): cola de tareas con progreso y cancelación`.

### Task 4: `sp-pdf` — PDFium: abrir, contar, renderizar

**Files:**
- Create: `scripts/fetch-pdfium.ps1`, `vendor/pdfium/LICENSE`, `crates/sp-pdf/src/{lib,service,render}.rs`, `crates/sp-pdf/tests/open_render.rs`, `tests/fixtures/protegido-123.pdf`, `tests/fixtures/no-es-pdf.pdf`

**Interfaces:**
- Consumes: `SpError`, `ErrorCode` (Task 2)
- Produces:
  - `struct PdfService` — `fn new(pdfium_dir: &Path) -> SpResult<Self>`; `fn open(&self, path: &Path, password: Option<&str>) -> SpResult<PdfDoc>`
  - `struct PdfDoc` — `fn page_count(&self) -> usize`, `fn page_size_pt(&self, index: usize) -> (f32, f32)`, `fn render_page(&self, index: usize, width_px: u32) -> SpResult<image::RgbaImage>`
  - Helper de tests: `sp_pdf::test_service() -> PdfService` (usa `vendor/pdfium/bin`)

- [ ] **Step 1:** `fetch-pdfium.ps1` descarga `pdfium-win-x64.tgz` de bblanchon/pdfium-binaries con un tag fijado en `$PdfiumTag` (el compatible con la versión de `pdfium-render` elegida), verifica SHA-256 y extrae a `vendor/pdfium/`. Crear los fixtures: `protegido-123.pdf` (contraseña de apertura `123`, hecho con `qpdf --encrypt 123 123 256 -- in.pdf out.pdf` en desarrollo) y `no-es-pdf.pdf` (texto plano renombrado).
- [ ] **Step 2: Tests que fallan:**
  - ejemplo `thesis` → `page_count() == 107`; `manual` → 36; `presentation` → 16; `spreadsheet` → 3
  - `presentation` página 0: ancho > alto (apaisada)
  - `render_page(0, 800)` da una imagen de 800 px de ancho y no es toda blanca
  - `protegido-123.pdf` sin contraseña → `Err(Password)`; con `"mal"` → `Err(Password)`; con `"123"` → `Ok`, 1+ páginas
  - `no-es-pdf.pdf` → `Err(CorruptPdf)`
  - `render_page(page_count, …)` → `Err` (índice fuera de rango), sin pánico
- [ ] **Step 3:** `cargo test -p sp-pdf` → FAIL.
- [ ] **Step 4:** Implementar con `pdfium-render` (enlace dinámico). Mapear `PdfiumError::PdfiumLibraryInternalError(PasswordError)` → `Password`, errores de formato → `CorruptPdf`. `PdfDoc` guarda el documento y no es `Send`: el servicio vive en un hilo dedicado (Task 7 lo envuelve).
- [ ] **Step 5:** → PASS.
- [ ] **Step 6:** Commit `feat(sp-pdf): abrir y renderizar con PDFium`.

### Task 5: `sp-convert` — formatos, motores, registro y validador

**Files:**
- Create: `crates/sp-convert/src/{lib,format,engine,registry,validate}.rs`, `crates/sp-convert/tests/{format,registry,validate}.rs`

**Interfaces:**
- Consumes: `SpResult`, `JobCtx` (Tasks 2–3), `PdfService` (Task 4)
- Produces:
  - `enum Format { Pdf, Doc, Docx, Odt, Rtf, Txt, Hwp, Epub, Pages, Xls, Xlsx, Ods, Csv, Tsv, Ppt, Pptx, Odp, Html, Jpg, Png, Gif, Bmp, Tiff, Webp, Heic, Avif, Svg, Zip }` con `fn from_path(&Path) -> Option<Format>` (por extensión, sin distinguir mayúsculas; `jpeg`/`jfif`→Jpg, `tif`→Tiff, `htm`→Html) y `fn extension(&self) -> &'static str`
  - `enum EngineId { LibreOffice, MsOffice, Reflow, Image, WebView }` (serde)
  - `enum Availability { Ready, Missing(String), Unlicensed, Failed(String) }`
  - `struct ConvertRequest { pub input: PathBuf, pub from: Format, pub to: Format, pub options: serde_json::Value, pub output: OutputTarget }`
  - `trait ConversionEngine: Send + Sync { fn id(&self) -> EngineId; fn supports(&self, from: Format, to: Format) -> bool; fn probe(&self) -> Availability; fn convert(&self, req: &ConvertRequest, ctx: &JobCtx) -> SpResult<Vec<PathBuf>>; }`
  - `enum EngineMode { Auto, LibreOffice, MsOffice }` (serde)
  - `struct Registry` — `fn register(&mut self, e: Arc<dyn ConversionEngine>)`, `fn select(&self, from: Format, to: Format, mode: EngineMode) -> SpResult<Arc<dyn ConversionEngine>>`, `fn fallback(&self, from: Format, to: Format, failed: EngineId) -> Option<Arc<dyn ConversionEngine>>`
  - `enum Expect { PdfPages(Option<usize>), Ooxml, Images(usize) }`, `fn validate_output(paths: &[PathBuf], expect: Expect, pdf: &PdfService) -> SpResult<()>`
  - `struct ConvertRunner` (implementa `JobRunner`): lee `spec.options.to` y `spec.options.engine_mode`, elige motor, convierte, valida, y devuelve `JobOutcome { engine: Some(<EngineId en snake_case, p. ej. "libre_office">) }`

- [ ] **Step 1: Tests que fallan:**
  - `Format::from_path("FOTO.JPEG") == Some(Jpg)`, `"x.htm"` → Html, `"x.tif"` → Tiff, `"x.exe"` → None
  - registro con motores falsos: `select(Docx, Pdf, Auto)` con MsOffice `Ready` y LibreOffice `Ready` → MsOffice; con MsOffice `Unlicensed` → LibreOffice; con modo `MsOffice` y MsOffice `Unlicensed` → `Err(EngineUnavailable)` (no cambia de motor en silencio)
  - `fallback(Docx, Pdf, MsOffice)` → LibreOffice; `fallback(Docx, Pdf, LibreOffice)` → None
  - `select` sin ningún motor que soporte el par → `Err(Unsupported)`
  - validador: archivo vacío → `InvalidOutput`; PDF con 3 páginas y `PdfPages(Some(3))` → Ok, con `Some(4)` → `InvalidOutput`; `.docx` que no es ZIP → `InvalidOutput`; ZIP sin `[Content_Types].xml` → `InvalidOutput`
  - `ConvertRunner` con validación fallida borra la salida inválida (no queda basura) y devuelve `InvalidOutput`
- [ ] **Step 2:** `cargo test -p sp-convert` → FAIL.
- [ ] **Step 3:** Implementar. Prioridad en `Auto`: MsOffice > LibreOffice para Office→PDF; Reflow > LibreOffice para PDF→Office; único motor en el resto. `probe` se llama una vez y se cachea en el registro (método `refresh()`).
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(sp-convert): capa de motores, registro y validador`.

### Task 6: Motor de imágenes — imágenes → PDF y PDF → JPG/PNG

**Files:**
- Create: `crates/sp-pdf/src/create.rs`, `crates/sp-convert/src/engines/image.rs`, `crates/sp-convert/tests/image_engine.rs`, `tests/fixtures/img/{vertical.jpg,horizontal.png,anim.gif,plano.bmp,multi.tif,foto.webp}`

**Interfaces:**
- Consumes: `PdfService`, `ConversionEngine`, `validate_output` (Tasks 4–5)
- Produces:
  - `struct ImageToPdfOptions { page: PageSize /* A4 | Auto */, margin: Margin /* Small | None */, orientation: Orientation /* Auto */, merge: bool }` (serde, `camelCase`); `Small` = 20 pt
  - `PdfService::images_to_pdf(&self, images: &[PathBuf], opts: &ImageToPdfOptions, out: &Path) -> SpResult<()>`
  - `PdfDoc::extract_images(&self, out_dir: &Path, format: ImageFormat) -> SpResult<Vec<PathBuf>>`
  - `struct ImageEngine` (`EngineId::Image`): soporta {Jpg,Png,Gif,Bmp,Tiff,Webp}→Pdf y Pdf→{Jpg,Png}; opciones Pdf→imagen: `{ mode: "pages" | "extract", dpi: 150 }`

- [ ] **Step 1: Tests que fallan:**
  - 6 imágenes con `merge: true`, A4, margen pequeño → 1 PDF de 6 páginas; cada página 595×842 pt (vertical) o 842×595 (si la imagen es horizontal: orientación auto)
  - `page: Auto, margin: None` → tamaño de página = tamaño de la imagen a 72 dpi
  - `merge: false` → 6 PDFs, nombres `<imagen>-convertido.pdf`
  - TIFF multipágina → una página por fotograma; GIF animado → solo el primer fotograma
  - JPG con orientación EXIF 6 → la página sale girada correctamente (el ancho visible < alto)
  - Pdf→Png `mode: pages` sobre el `_xls` → 3 archivos `-pagina-1.png`…`-pagina-3.png`, 150 dpi (≈1240 px de ancho en A4)
  - Pdf→Jpg `mode: extract` sobre `presentation` → ≥ 1 imagen; PDF sin imágenes (`_xls`) → `Err(NothingToExtract)`
- [ ] **Step 2:** `cargo test -p sp-convert --test image_engine` → FAIL.
- [ ] **Step 3:** Implementar con `image` (decodificar, aplicar EXIF con `kamadak-exif`) y la API de creación de `pdfium-render` (`PdfPageImageObject`); JPEG se incrusta sin recomprimir cuando no hay rotación.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(convert): motor de imágenes ↔ PDF`.

### Task 6b: HEIC → PDF (libheif como DLL LGPL)

**Files:**
- Modify: `crates/sp-convert/src/engines/image.rs`, `scripts/fetch-pdfium.ps1` → renombrar a `scripts/fetch-vendor.ps1` (añade libheif + libde265 de vcpkg a `vendor/libheif/`), `THIRD_PARTY_LICENSES.md`
- Test: `crates/sp-convert/tests/heic.rs`, `tests/fixtures/img/iphone.heic`

**Interfaces:**
- Produces: `ImageEngine::supports(Heic, Pdf) == true` solo si `vendor/libheif/heif.dll` carga; si no, `probe` devuelve `Missing("libheif")` para ese par.

- [ ] **Step 1: Test que falla:** `iphone.heic` → PDF de 1 página con proporción igual a la de la foto (±1 %).
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Cargar libheif dinámicamente (`libheif-rs` con enlace dinámico) y decodificar a RGBA antes de la ruta normal.
- [ ] **Step 4:** → PASS. Añadir avisos LGPL a `THIRD_PARTY_LICENSES.md`.
- [ ] **Step 5:** Commit `feat(convert): HEIC a PDF`.

### Task 7: Puente Tauri — comandos, eventos y protocolo de páginas

**Files:**
- Create: `app/src-tauri/src/{commands,events,protocol}.rs`, `app/src/ipc/{types.ts,client.ts}`, `app/src/ipc/client.test.ts`
- Modify: `app/src-tauri/src/main.rs`

**Interfaces:**
- Consumes: `JobQueue`, `JobEvent` (Task 3), `PdfService` (Task 4), `Registry`, `ConvertRunner` (Task 5), `ImageEngine` (Task 6)
- Produces (comandos Tauri; tipos TS espejo en `types.ts`):
  - `open_document(path: String, password: Option<String>) -> DocInfo { doc_id: String, name: String, page_count: usize, pages: Vec<(f32,f32)> }`
  - `close_document(doc_id: String)`
  - `submit_job(spec: JobSpec) -> String` · `cancel_job(id: String)`
  - `reveal_in_folder(path: String)` · `open_path(path: String)`
  - Evento `job://event` con el payload `JobEvent`
  - Protocolo `spdf://page/{doc_id}/{index}?w={px}` → PNG (renderizado en el hilo de PDFium)
  - Errores de comandos serializados como `{ code, message }` (`message = message_es`)

- [ ] **Step 1: Tests que fallan:**
  - Rust: `protocol::parse_page_url("spdf://page/abc/3?w=900") == Some(("abc", 3, 900))`; `w` se limita a `[64, 4096]`; URL malformada → None
  - Rust: el actor de PDFium (hilo dedicado + canal) atiende `open` y `render` concurrentes desde 8 hilos sin pánico (con el fixture `_xls`)
  - TS (`client.test.ts`, `invoke` simulado): `openDocument` devuelve `DocInfo`; un error `{code:"password"}` se lanza como `SpError` con `code === "password"`
  - Rust: `validate_input_path(p, &[Format::Pdf])` (nuevo, en `commands.rs`) acepta un PDF existente y rechaza: ruta inexistente, una carpeta, `C:\x\..\..\Windows\System32\cmd.exe` (extensión no permitida tras canonicalizar), y rutas UNC `\\servidor\…` → `Err(Unsupported)`; `submit_job` valida cada entrada igual antes de encolar
  - Rust: `spdf://page/<doc_id desconocido>/0` → 404, no pánico; `doc_id` solo acepta UUID
  - Config: test que lee `tauri.conf.json` y `capabilities/*.json` y falla si aparece `fs:`, `shell:`, `http:` o `process:` con alcance global, o si la CSP contiene `http:`/`https:`/`*`
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar (cargar `tauri-rust`, `tauri-security`). Capability `main` solo con los comandos propios + `core:event` + `core:window` necesarios; CSP `default-src 'self'; img-src 'self' spdf: data: blob:; style-src 'self' 'unsafe-inline'; font-src 'self'`. PDFium vive en un único hilo «actor» (`std::thread` + `crossbeam_channel`) porque sus documentos no son `Send`. `pdfium.dll` se empaqueta como recurso Tauri (`bundle.resources`).
- [ ] **Step 4:** `cargo test -p seraphin-pdf-app` y `pnpm -C app vitest run` → PASS.
- [ ] **Step 5:** Commit `feat(app): comandos, eventos y protocolo de páginas`.

### Task 8: Visor de uso diario

**Files:**
- Create: `app/src/ui/{Button,Card,Segmented,Field,Switch,Tabs}.tsx`, `app/src/features/viewer/{store.ts,store.test.ts,visible.ts,visible.test.ts,Viewer.tsx,PageList.tsx,PasswordPrompt.tsx,Toolbar.tsx}`, `app/src-tauri/tests/large_doc.rs`

**Interfaces:**
- Consumes: `openDocument`, `closeDocument`, `spdf://` (Task 7)
- Produces: `useViewer` (zustand) — `tabs: Tab[]`, `activeId`, `openPath(path)`, `close(id)`, `activate(id)`, `setZoom(id, z)`, `submitPassword(id, pw)`; `Tab = { id, path, name, status: "loading" | "ready" | "password" | "error", doc?: DocInfo, error?: SpError, zoom, page }`

- [ ] **Step 1: Tests que fallan:**
  - `store.test.ts`: `openPath` del mismo `path` dos veces → una sola pestaña, la existente queda activa; comparación de rutas sin distinguir mayúsculas y normalizando `\`/`/`
  - error `password` → pestaña en estado `password`; `submitPassword` correcta → `ready`; incorrecta → sigue en `password` con `error.message`
  - error `corrupt_pdf` → pestaña `error` con el mensaje en español; las demás pestañas no cambian
  - cerrar la pestaña activa activa la vecina de la derecha (o la izquierda si era la última)
  - `visible.test.ts`: `visiblePages(pageHeights, scrollTop, viewportH, overscan=2)` devuelve solo índices visibles ± 2
  - `large_doc.rs`: abrir la tesis (107 p.) y renderizar la página 0 a 1200 px en < 1500 ms (debug: < 4000 ms; el umbral de 1500 se comprueba en `--release`)
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar los componentes Seraphin según `seraphin-interfaz` (botones de la misma caja, Switch, Segmented, Card). Lista virtual: alturas desde `DocInfo.pages`, `<img src="spdf://…">` solo para visibles; caché LRU de 40 páginas en el actor de PDFium. Barra: zoom (ajustar a ancho, 50–400 %), página actual / total, ir a página. Pestañas arriba con cierre y `Ctrl+W`, `Ctrl+Tab`.
- [ ] **Step 4:** → PASS. Comprobación manual: la tesis se desplaza con fluidez; el `_ppt` se ve apaisado.
- [ ] **Step 5:** Commit `feat(viewer): visor con pestañas y documentos grandes`.

### Task 9: Inicio, arrastrar y soltar, pantallas de imágenes y panel de tareas

**Files:**
- Create: `app/src/features/home/{Home.tsx,tools.ts,tools.test.ts,route.ts,route.test.ts}`, `app/src/features/jobs/{store.ts,store.test.ts,JobsPanel.tsx}`, `app/src/features/images/{ImagesToPdf.tsx,PdfToImages.tsx}`

**Interfaces:**
- Consumes: `submitJob`, `cancelJob`, `onJobEvent`, `revealInFolder`, `openPath` (Task 7); `useViewer` (Task 8)
- Produces:
  - `TOOLS: ToolDef[]` — `{ id, nombre, categoria: "Convertir" | "Organizar" | "Editar" | "Firmar y seguridad" | "Comprimir", acepta: Format[], disponible: boolean }`; en esta fase `disponible` solo para ver PDF, imágenes→PDF, PDF→JPG/PNG
  - `routeDrop(paths: string[]): DropAction[]` con `DropAction = { kind: "open-pdf", paths } | { kind: "tool", toolId, paths } | { kind: "unsupported", paths }`
  - `useJobs` — `jobs: JobView[]` alimentado por `job://event`; `JobView = { id, titulo, estado, fraction, stage, outputs, engine, error }`

- [ ] **Step 1: Tests que fallan:**
  - `routeDrop(["a.pdf"])` → `open-pdf` (varios PDFs → una pestaña por cada uno); `["a.jpg","b.png"]` → tool `images-to-pdf`; mezcla `["a.pdf","b.jpg"]` → `open-pdf` para los PDFs y tool `images-to-pdf` para las imágenes (el tipo de retorno es una lista de acciones: `routeDrop(paths): DropAction[]`); `["x.exe"]` → `[{ kind: "unsupported", paths: ["x.exe"] }]`
  - `tools.test.ts`: las 5 categorías existen y cada herramienta del §6 del spec está en `TOOLS` (las no disponibles con `disponible: false`, mostradas con la etiqueta «Pronto»)
  - `jobs/store.test.ts`: la secuencia Queued→Progress→Done deja `estado: "hecho"` con `outputs`; Failed deja `error.message`; Cancelled deja `estado: "cancelado"`
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar. Inicio: tarjetas por categoría (título de sección crema en mayúsculas pequeñas), zona de soltar que ocupa la ventana. Imágenes→PDF: lista reordenable de miniaturas, Segmented A4/Auto, márgenes Pequeño/Ninguno, Switch «Unir en un solo PDF». PDF→imagen: Segmented Páginas/Imágenes, JPG/PNG. Panel de tareas lateral: progreso, «Abrir», «Mostrar en carpeta», «Cancelar», motor usado.
- [ ] **Step 4:** → PASS; prueba manual: soltar 3 fotos → PDF unido aparece junto al original y se abre en una pestaña.
- [ ] **Step 5:** Commit `feat(app): inicio, herramientas de imagen y panel de tareas`.

### Task 10: Una sola instancia, «Abrir con» y app predeterminada, instalador

**Files:**
- Create: `app/src-tauri/src/instance.rs`, `app/src-tauri/tests/args.rs`, `THIRD_PARTY_LICENSES.md` (PDFium, libheif, crates; generado con `cargo about` + `pnpm licenses`)
- Modify: `app/src-tauri/tauri.conf.json` (`bundle.targets: ["nsis"]`, `bundle.fileAssociations: [{ ext: ["pdf"], name: "Documento PDF", role: "Viewer" }]`, `bundle.resources` con `pdfium.dll`), `app/src-tauri/src/main.rs`

**Interfaces:**
- Consumes: `useViewer.openPath` (Task 8) vía evento `app://open-files`
- Produces: `fn files_from_args(args: &[String], cwd: &Path) -> Vec<PathBuf>` (ignora flags, resuelve relativas, solo existentes)

- [ ] **Step 1: Tests que fallan** (`args.rs`): `["seraphin.exe", "C:\\a b\\x.pdf"]` → `[C:\a b\x.pdf]`; rutas relativas se resuelven contra `cwd`; flags que empiezan por `-` se ignoran; rutas inexistentes se descartan.
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar con `tauri-plugin-single-instance`: la segunda instancia envía sus args a la primera, que emite `app://open-files` y enfoca/restaura la ventana. Arranque en frío: mismos args → mismas pestañas.
- [ ] **Step 4:** → PASS. `pnpm -C app tauri build` genera el instalador NSIS.
- [ ] **Step 5: Verificación manual en Windows 11:** instalar; clic derecho en un PDF → «Abrir con» lista «Seraphin PDF»; fijarla como predeterminada en Configuración → Aplicaciones predeterminadas; doble clic en dos PDFs seguidos → una ventana con dos pestañas; doble clic otra vez en el primero → no se duplica. Con la red desactivada la app funciona igual.
- [ ] **Step 6:** Commit `feat(app): instancia única, asociación de PDF e instalador`.
