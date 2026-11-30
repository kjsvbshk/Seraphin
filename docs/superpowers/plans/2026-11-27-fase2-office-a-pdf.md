# Seraphin PDF · Fase 2 — Office, HTML, EPUB y ZIP → PDF — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Convertir a PDF, sin conexión, documentos (doc, docx, odt, rtf, txt, hwp, epub, pages), hojas (xls, xlsx, ods, csv, tsv), presentaciones (ppt, pptx, odp), HTML y ZIP, con LibreOffice incluido como motor garantizado y Microsoft Office como motor preferido solo si tiene licencia activa.

**Architecture:** Nuevos motores que implementan `ConversionEngine` (Fase 1, Task 5): `LibreOfficeEngine`, `MsOfficeEngine`, `WebViewEngine` (HTML/EPUB) y un enrutador ZIP. La UI añade la pantalla «Convertir a PDF», Ajustes (modo de motor) y el reintento con LibreOffice.

**Tech Stack:** Lo de la Fase 1 + LibreOffice (MSI, instalación administrativa) como recurso, PowerShell + COM para Office, `zip` crate, WebView2 `PrintToPdf` vía `webview2-com`, `tauri-plugin-store`.

**Spec:** `docs/superpowers/specs/2026-11-27-seraphin-pdf-design.md` (§8 capa de motores, modos, detección de Office, validador; §9 decisiones de LibreOffice/Office)

**Requisito previo:** Fase 1 completa (`sp-core`, `sp-pdf`, `sp-convert`, cola, puente Tauri, panel de tareas).

## Global Constraints

- Todo lo de la Fase 1 (local, licencias, nunca sobrescribir, español, identidad Seraphin).
- LibreOffice se lanza siempre con perfil aislado por tarea (`-env:UserInstallation=file:///<temp>/lo-profile`), `--headless --norestore --nolockcheck --nodefault --nologo`, y con la comprobación de actualizaciones desactivada en ese perfil.
- Office solo se usa si: está instalado, alguna licencia de Office (que no sea OneNote Free) está activa y una conversión de prueba funciona. Nunca se elige Office en silencio si el usuario fijó «LibreOffice».
- Tiempo límite por conversión: 180 s (configurable en Ajustes); al vencer se mata el proceso → `Timeout`.
- HWP y Pages son «mejor esfuerzo»: el resultado incluye el aviso «Formato con soporte parcial; revisa el resultado.»

## Review Focus

1. **LibreOffice ya abierto por el usuario** mientras la app convierte → la conversión funciona y no cierra ni bloquea su LibreOffice (perfil aislado). Test en Task 1.
2. **Documento Office protegido con contraseña o dañado** → error claro (`Password` / `CorruptPdf`), sin proceso colgado en segundo plano. Test en Task 1 y Task 3.
3. **Office pierde la licencia (o Microsoft lo pasa a solo lectura) entre sesiones** → la comprobación lo detecta al arrancar, «Automático» pasa a LibreOffice y se informa en el resultado qué motor se usó. Test en Task 3.
4. **Cancelar una conversión larga** → el proceso de LibreOffice/Office muere y la carpeta temporal se borra. Test en Task 1 y Task 3.
5. **ZIP con rutas peligrosas (`../../x.docx`) o archivos no soportados** → no se escribe fuera del temporal; los no soportados se listan como omitidos. Test en Task 5.

---

## Estructura de archivos

```
crates/sp-office/src/{lib,soffice,locate,profile,msoffice,license}.rs
crates/sp-office/scripts/office-convert.ps1
crates/sp-office/tests/{libreoffice,msoffice,license}.rs
crates/sp-convert/src/engines/{webview,zip}.rs        (WebView usa un trait inyectado; la impl vive en la app)
app/src-tauri/src/print_to_pdf.rs
app/src/features/convert/{ToPdf.tsx,Settings.tsx,settings.ts,settings.test.ts}
scripts/fetch-libreoffice.ps1
tests/fixtures/office/{muestra.docx,muestra.doc,muestra.odt,muestra.rtf,muestra.txt,muestra.xlsx,muestra.xls,muestra.ods,muestra.csv,muestra.tsv,muestra.pptx,muestra.ppt,muestra.odp,protegido.docx,danado.docx,muestra.html,muestra.epub,muestra.pages,muestra.zip,peligroso.zip}
tests/fixtures/ospp/{grace-expired.txt,licensed.txt,onenote-only.txt}
```

Cada fixture Office contiene el texto exacto `Seraphin prueba <ext>` (p. ej. `Seraphin prueba xlsx`) para comprobar el PDF por su texto. `tests/fixtures/ospp/grace-expired.txt` es la salida real de `OSPP.VBS /dstatus` de este equipo (2026-11-27, ver la conversación de diseño): dos productos `---NOTIFICATIONS---` con `0xC004F009` y OneNote Free `---LICENSED---`.

---

### Task 1: Motor LibreOffice

**Files:**
- Create: `crates/sp-office/src/{lib,soffice,locate,profile}.rs`, `crates/sp-office/tests/libreoffice.rs`, fixtures Office

**Interfaces:**
- Consumes: `ConversionEngine`, `ConvertRequest`, `Availability`, `JobCtx`, `TempWorkspace`, `output_path` (Fase 1)
- Produces:
  - `fn locate_soffice(resource_dir: Option<&Path>) -> Option<PathBuf>` — primero `<resource_dir>/libreoffice/program/soffice.com`, luego `HKLM\SOFTWARE\LibreOffice\UNO\InstallPath`, luego `C:\Program Files\LibreOffice\program\soffice.com`
  - `fn write_profile(dir: &Path) -> SpResult<()>` — crea `user/registrymodifications.xcu` con `UpdateCheck/AutoCheckEnabled=false` y sin diálogo de primer arranque
  - `struct LibreOfficeEngine { soffice: Option<PathBuf>, timeout: Duration }` (`EngineId::LibreOffice`); `supports(x, Pdf)` para Doc, Docx, Odt, Rtf, Txt, Hwp, Pages, Xls, Xlsx, Ods, Csv, Tsv, Ppt, Pptx, Odp, Html; y `supports(Pdf, Docx|Xlsx|Pptx)` como respaldo (usa `--infilter=writer_pdf_import` / `impress_pdf_import`)
  - `fn run_soffice(soffice: &Path, args: &[OsString], ctx: &JobCtx, timeout: Duration) -> SpResult<()>` — mata el árbol de procesos al cancelar/vencer (Job Object de Windows)

- [ ] **Step 1: Tests que fallan** (se saltan con `eprintln!("LibreOffice no encontrado")` si `locate_soffice` es None; en CI de desarrollo LibreOffice está instalado):
  - para cada fixture `muestra.<ext>` del grupo Office → PDF válido (`validate_output(PdfPages(None))`) cuyo texto extraído (PDFium, página 0) contiene `Seraphin prueba <ext>`
  - CSV con `;` y acentos (`Año;Señal`) → el PDF contiene `Año` y `Señal` (se pasa el filtro `--infilter=CSV:44,34,76` o `59` según detección del separador)
  - `protegido.docx` → `Err(Password)` en < 30 s (LibreOffice no pide contraseña: se detecta por código de salida/sin salida y se mapea)
  - `danado.docx` → `Err(CorruptPdf)` o `Err(EngineFailed)`, nunca cuelgue
  - con un `soffice` de usuario abierto (`soffice --headless --accept=…` lanzado en el test) la conversión funciona y ese proceso sigue vivo al terminar
  - cancelación a los 200 ms de una conversión de `muestra.pptx` → `Err(Cancelled)`, no queda ningún `soffice.bin` hijo, la carpeta temporal no existe
  - `timeout = 1 ms` → `Err(Timeout)`
- [ ] **Step 2:** `cargo test -p sp-office --test libreoffice` → FAIL.
- [ ] **Step 3:** Implementar. Flujo: `TempWorkspace` → copia de la entrada con nombre ASCII seguro (evita problemas de rutas con acentos en la línea de órdenes) → `soffice --convert-to pdf --outdir <tmp>` → mover el PDF a `output_path(input, "-convertido", "pdf", target)` → validar. Hojas de cálculo: exportar todas las hojas (filtro `calc_pdf_Export` por defecto).
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(office): motor LibreOffice con perfil aislado`.

### Task 2: LibreOffice incluido en el instalador

**Files:**
- Create: `scripts/fetch-libreoffice.ps1`
- Modify: `app/src-tauri/tauri.conf.json` (`bundle.resources`: `vendor/libreoffice/**` → `libreoffice/`), `THIRD_PARTY_LICENSES.md`, `app/src-tauri/src/main.rs` (pasa `resource_dir` a `locate_soffice`)

**Interfaces:**
- Produces: `vendor/libreoffice/program/soffice.com` presente tras el script; la app instalada encuentra el LibreOffice incluido aunque no haya ninguno en el sistema.

- [ ] **Step 1:** Script: descarga el MSI x64 de LibreOffice de una versión fijada (`$LoVersion`, verificación SHA-256), `msiexec /a <msi> /qn TARGETDIR=<tmp>` (instalación administrativa, no toca el sistema), copia `<tmp>/LibreOffice` a `vendor/libreoffice/`. Elimina `help/`, `share/extensions/` de diccionarios no `es`/`en` y el SDK para reducir tamaño; deja `readmes/` y `license*`.
- [ ] **Step 2: Test que falla:** test de integración `bundled_libreoffice_converts`: `locate_soffice(Some("vendor"))` encuentra el incluido y convierte `muestra.docx`.
- [ ] **Step 3:** → FAIL antes del script, PASS después.
- [ ] **Step 4:** `pnpm -C app tauri build`; anotar en `docs/superpowers/specs/2026-11-27-seraphin-pdf-design.md` §9 el tamaño real del instalador. Verificación manual: en una máquina (o usuario de Windows) sin LibreOffice instalado y sin red, convertir `muestra.xlsx` desde la app instalada.
- [ ] **Step 5:** Commit `build: incluir LibreOffice en el instalador`.

### Task 3: Motor Microsoft Office (solo con licencia activa)

**Files:**
- Create: `crates/sp-office/src/{msoffice,license}.rs`, `crates/sp-office/scripts/office-convert.ps1`, `crates/sp-office/tests/{license,msoffice}.rs`, `tests/fixtures/ospp/*.txt`

**Interfaces:**
- Produces:
  - `enum OfficeLicense { Active, Inactive, Unknown }`; `fn parse_ospp(output: &str) -> OfficeLicense` — `Active` si algún bloque tiene `LICENSE STATUS:  ---LICENSED---` y su `LICENSE NAME` no contiene `OneNoteFree`; `Inactive` si hay bloques pero ninguno cumple; `Unknown` si no hay bloques
  - `fn office_license() -> OfficeLicense` — ejecuta `cscript //nologo "<Office16>\OSPP.VBS" /dstatus`; si da `Unknown`, consulta las licencias de suscripción en `%LOCALAPPDATA%\Microsoft\Office\Licenses` (existencia de licencias vigentes ⇒ `Active`)
  - `struct MsOfficeEngine` (`EngineId::MsOffice`): `supports` Doc, Docx, Odt, Rtf, Txt → Pdf (Word), Xls, Xlsx, Ods, Csv → Pdf (Excel), Ppt, Pptx, Odp → Pdf (PowerPoint), y Pdf → Docx (Word abre PDF); `probe()` = instalado + `office_license() == Active` + conversión de prueba de un `.docx` mínimo; el resultado del `probe` se guarda en `<app_config>/office-probe.json` con la versión de `WINWORD.EXE` y solo se repite si cambia la versión o tiene > 7 días
  - `office-convert.ps1 -Input <p> -Output <p> -App Word|Excel|PowerPoint` — COM invisible, `DisplayAlerts` desactivado, abre solo lectura, `ExportAsFixedFormat`/`SaveAs(…, 32)`, cierra sin guardar y sale con código 0/2 (contraseña)/3 (dañado)/1 (otro)

- [ ] **Step 1: Tests que fallan:**
  - `parse_ospp(grace-expired.txt) == Inactive` (fixture real de este equipo); `licensed.txt` → `Active`; `onenote-only.txt` → `Inactive`; cadena vacía → `Unknown`
  - con un `LicenseProbe` falso `Inactive`, `MsOfficeEngine::probe() == Unlicensed` y `Registry::select(Docx, Pdf, Auto)` devuelve LibreOffice
  - `select(Docx, Pdf, MsOffice)` con Office `Unlicensed` → `Err(EngineUnavailable)` y el mensaje sugiere cambiar a LibreOffice en Ajustes
  - (solo si `office_license() == Active`, si no se salta) `muestra.docx`, `muestra.xlsx`, `muestra.pptx` → PDFs con `Seraphin prueba <ext>`; cancelar mata `WINWORD.EXE` lanzado por la tarea (y no otro abierto por el usuario: se compara el PID creado)
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar. La cola serializa el motor Office (1 conversión a la vez: COM de Office no es concurrente).
- [ ] **Step 4:** → PASS. En este equipo el resultado esperado hoy es `Unlicensed` → Automático usa LibreOffice.
- [ ] **Step 5:** Commit `feat(office): motor Microsoft Office con comprobación de licencia`.

### Task 4: HTML y EPUB → PDF con WebView2

**Files:**
- Create: `crates/sp-convert/src/engines/webview.rs`, `app/src-tauri/src/print_to_pdf.rs`, `crates/sp-convert/tests/epub.rs`

**Interfaces:**
- Produces:
  - `trait HtmlPrinter: Send + Sync { fn print(&self, html_file: &Path, out_pdf: &Path, ctx: &JobCtx) -> SpResult<()>; }` (la app inyecta la implementación con WebView2)
  - `fn epub_to_html(epub: &Path, work: &Path) -> SpResult<PathBuf>` — lee `META-INF/container.xml` → OPF → `spine` en orden, concatena los `<body>` en un único `libro.html` con salto de página entre capítulos, reescribe rutas de imágenes/CSS a la copia extraída
  - `struct WebViewEngine { printer: Arc<dyn HtmlPrinter> }` (`EngineId::WebView`): Html → Pdf, Epub → Pdf; Html se prefiere sobre LibreOffice en `Auto`
  - `print_to_pdf.rs`: ventana Tauri oculta que carga `file:///…` con JavaScript y red **desactivados** (bloquear `http(s)://` con un manejador de peticiones), espera `NavigationCompleted` y llama a `ICoreWebView2_7::PrintToPdf` con A4 y márgenes de 1 cm (los del análisis de Smallpdf)

- [ ] **Step 1: Tests que fallan:**
  - `epub_to_html(muestra.epub)` → HTML con los capítulos en el orden del `spine` (el fixture tiene «Capítulo uno», «Capítulo dos», «Capítulo tres») y las imágenes apuntan a archivos existentes
  - EPUB sin `container.xml` → `Err(Unsupported)` con detalle «EPUB dañado»
  - (integración en la app) `muestra.html` → PDF con su texto; un `<img src="https://…">` no provoca ninguna petición de red (el manejador registra 0 peticiones salientes)
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(convert): HTML y EPUB a PDF con WebView2`.

### Task 5: ZIP → PDF y Pages (mejor esfuerzo)

**Files:**
- Create: `crates/sp-convert/src/engines/zip.rs`, `crates/sp-convert/tests/zip.rs`
- Modify: `crates/sp-office/src/soffice.rs` (respaldo Pages)

**Interfaces:**
- Consumes: `Registry::select` (Fase 1)
- Produces:
  - `struct ZipRunner` — descomprime en `TempWorkspace`, convierte cada archivo soportado con el motor que elija el registro y devuelve un PDF por archivo en `<zip>-convertido/`; `JobOutcome.outputs` = PDFs, y omitidos en `options.skipped`
  - `fn pages_preview(pages: &Path, work: &Path) -> SpResult<PathBuf>` — devuelve `QuickLook/Preview.pdf` si existe, si no `preview.jpg` (→ motor de imágenes)

- [ ] **Step 1: Tests que fallan:**
  - `muestra.zip` (un docx, un jpg, un txt, un exe) → 3 PDFs, el exe en omitidos
  - `peligroso.zip` con entrada `../../fuera.txt` → la entrada se omite y no existe ningún archivo fuera del temporal
  - ZIP dentro de ZIP → se omite (sin recursión)
  - `muestra.pages` con LibreOffice fallando (motor falso) → PDF desde la vista previa y aviso de soporte parcial
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar con el crate `zip`, normalizando cada ruta y rechazando las que salen de la raíz.
- [ ] **Step 4:** → PASS.
- [ ] **Step 5:** Commit `feat(convert): ZIP y Pages a PDF`.

### Task 6: Pantalla «Convertir a PDF», Ajustes y reintento

**Files:**
- Create: `app/src/features/convert/{ToPdf.tsx,Settings.tsx,settings.ts,settings.test.ts}`
- Modify: `app/src/features/home/tools.ts` (activa las herramientas de esta fase), `app/src/features/jobs/JobsPanel.tsx`, `app/src-tauri/src/commands.rs` (`get_engines() -> Vec<EngineStatus { id, availability, version }>`, `set_engine_mode(mode)`, `retry_job(id, engine: EngineId)`)

**Interfaces:**
- Consumes: `Registry::fallback` (Fase 1), motores de las Tasks 1–5
- Produces: `useSettings` — `engineMode: "auto" | "libreoffice" | "msoffice"`, `timeoutSec: number` (por defecto 180), persistidos con `tauri-plugin-store`

- [ ] **Step 1: Tests que fallan:**
  - `settings.test.ts`: valor por defecto `auto`/180; cambiar y recargar conserva el valor
  - `JobsPanel`: tarea `Done` muestra «Convertido con LibreOffice» / «Convertido con Microsoft Office»; tarea `Failed` con motor MsOffice muestra el botón «Reintentar con LibreOffice», que llama a `retry_job(id, "libre_office")`
  - Ajustes: la opción «Microsoft Office» aparece deshabilitada con el texto «Sin licencia activa» cuando `get_engines` informa `Unlicensed`
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3:** Implementar. «Convertir a PDF»: zona de soltar que acepta todos los formatos de la fase, lista de archivos con su formato detectado, botón primario «Convertir». Ajustes: Segmented Automático / LibreOffice / Microsoft Office, estado de cada motor, tiempo límite, enlace a «Licencias de terceros».
- [ ] **Step 4:** → PASS. Verificación manual: con la red desactivada, soltar en la app los originales de `docs/examples` si el usuario los aporta en Office (o los fixtures) → PDFs correctos; el resultado indica el motor.
- [ ] **Step 5:** Commit `feat(app): convertir a PDF, ajustes de motor y reintento`.
