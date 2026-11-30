# Fase 5 · Organizar — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Unir, dividir (rangos y una por archivo), extraer, borrar, rotar y organizar páginas de PDF (miniaturas con arrastrar y soltar y páginas en blanco), en local.

**Architecture:** Crate nuevo `sp-organize`: traduce cada herramienta a una lista de salidas, cada una una lista de páginas, y la ejecuta con `qpdf.exe` incluido, como proceso supervisado. La app añade la herramienta de tarea `organize` a la cola existente; React solo describe la operación.

**Tech Stack:** qpdf (binario oficial, Apache-2.0), Rust, Tauri 2, React; miniaturas con el protocolo `spdf` ya existente.

**Spec:** `docs/superpowers/specs/2026-11-27-seraphin-pdf-design.md` (§6 Organizar, §8).

## Global Constraints

- 100 % local, sin red en ejecución. La descarga de qpdf ocurre solo en `scripts/fetch-qpdf.ps1`, con versión y SHA-256 fijados.
- Nunca modificar ni sobrescribir archivos del usuario: las salidas se crean con `create_output`; qpdf escribe primero en un `TempWorkspace` y se copia al manejador creado.
- Contraseñas: nunca en la línea de órdenes (visible para otros procesos), ni en logs, ni conservadas para «Reintentar».
- qpdf con ruta fija dentro del paquete; se lanza con `TreeGuard::attach_limited` (1,5 GiB) y `JobCtx::wait_child`; su salida estándar y de error no van a logs.
- Rutas validadas en Rust; capabilities sin permisos nuevos.
- Interfaz en español con tuteo, solo tokens Seraphin, manejable con teclado.
- Verificación según AGENTS.md; `-j 1`. Sin git que escriba (lo hace el usuario): no hay pasos de commit.
- Licencias en `THIRD_PARTY_LICENSES.md`.

## Decisiones (corregibles)

- **qpdf como binario**, no PDFium ni lopdf: conserva anotaciones y campos de formulario, y la Fase 6 lo necesita para AES-256.
- **Una sola entrada → esa entrada es el documento principal** de qpdf (conserva marcadores, metadatos y la contraseña si la tenía). **Varias → `--empty`**: se pierden los marcadores y la protección, y se avisa.
- **Varias salidas → un ZIP**; una sola → PDF suelto.
- Sufijos: `-unido`, `-dividido` (ZIP o PDF), `-parte-N` (dentro del ZIP), `-extraido`, `-sin-paginas`, `-rotado`, `-organizado`.

## Review Focus

1. Ruta con acentos, japonés, espacios, paréntesis o que empieza por `@` o `-`: se procesa como archivo, nunca como opción de qpdf.
2. PDF dañado que qpdf recupera (código de salida 3): hay salida y un aviso; si no lo recupera, `CorruptPdf` sin salida a medias.
3. PDF firmado: se procesa y se avisa de que la firma deja de valer en la copia.
4. La misma página repetida y rotada distinto (`"1,1"`): cada copia conserva su giro.
5. PDF de cientos de páginas en «una por archivo» y en la vista de miniaturas: sin cargar todas las imágenes a la vez, cancelable.

---

### Task 1: qpdf incluido y localizado

**Files:** Create `scripts/fetch-qpdf.ps1`, `crates/sp-organize/{Cargo.toml,src/lib.rs,src/qpdf.rs}`, `crates/sp-organize/tests/qpdf.rs`. Modify `app/src-tauri/tauri.conf.json` (recursos `vendor/qpdf/bin` → `qpdf`, `vendor/qpdf/licenses` → `licenses/qpdf`), `app/src-tauri/build.rs` (mismo trato que tesseract), `THIRD_PARTY_LICENSES.md`, `README.md`.

**Interfaces — Produces:**
```rust
pub struct Qpdf { /* exe */ }
impl Qpdf {
    pub fn locate(dir: &Path) -> SpResult<Self>;            // dir/qpdf.exe; EngineUnavailable
    pub fn run(&self, args: &[String], ctx: &JobCtx) -> SpResult<QpdfRun>; // args por stdin con `@-`
}
pub struct QpdfRun { pub stdout: String, pub warnings: bool }  // exit 3 → warnings
```

- [ ] Script: descarga la última versión estable del ZIP `msvc64` de github.com/qpdf/qpdf, comprueba SHA-256 fijado contra el publicado, copia `qpdf.exe` y sus DLL a `vendor/qpdf/bin` y las licencias; `dumpbin /dependents` sin DLL que no sean del sistema o del paquete.
- [ ] Tests (rojo primero): `locate_fails_without_exe` → `EngineUnavailable`; `runs_version` (stdout contiene la versión fijada); `cancel_kills_process`; `wrong_password_maps_to_password` (`ErrorCode::Password`); `damaged_maps_to_corrupt_pdf`; `argument_with_newline_is_rejected`; `non_ascii_and_at_paths` (Review Focus 1). Un argumento por línea en stdin; rutas siempre absolutas.
- [ ] Implementar; `SP_REQUIRE_QPDF=1` convierte los SKIP en fallo, como Tesseract.
- [ ] `cargo test -j 1 -p sp-organize`, `cargo clippy -j 1 -p sp-organize --all-targets -- -D warnings`.

### Task 2: plan de páginas y rangos

**Files:** Create `crates/sp-organize/src/{ranges.rs,plan.rs}`, tests en los mismos archivos.

**Interfaces — Produces:**
```rust
pub fn parse_ranges(text: &str, pages: u32) -> SpResult<Vec<u32>>; // 1-based, en el orden escrito
pub enum Rotation { R0, R90, R180, R270 }
pub enum PageItem { Page { source: usize, page: u32, rotate: Rotation },
                    Blank { width_pt: f32, height_pt: f32 } }
pub struct OutputPlan { pub suffix: String, pub items: Vec<PageItem> }
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Operation {
    Merge,
    Split { mode: SplitMode },                 // {"ranges": ["1-3","4-"]} | "each"
    Extract { pages: String },
    Delete { pages: String },
    Rotate { rotations: BTreeMap<u32, u16> },  // página → grados horarios que se añaden
    Organize { items: Vec<ItemSpec> },         // {source,page,rotate} | {blank:[w,h]}
}
pub fn plan(op: &Operation, page_counts: &[u32]) -> SpResult<Vec<OutputPlan>>;
```

- [ ] Tests: `"1-3, 5, 8-"` con 10 → `[1,2,3,5,8,9,10]`; `"5-3"` → `[5,4,3]`; `"1,1"` → `[1,1]`; `""`, `"0"`, `"11"`, `"a"`, `"1--2"` → error `Unsupported` con `user_detail` en español que nombra el trozo; merge 2+3 → 5 items; split each 3 → sufijos `-parte-1..3`; delete repetidos se dedupican y borrar todas → `NoPages`; rotate con 45 → error; organize con fuente o página fuera de rango → error; blank fuera de 3–14400 pt → error; más de 5000 items o salidas → `TooLarge`.
- [ ] Implementar; `cargo test -j 1 -p sp-organize`, clippy.

### Task 3: ejecutar el plan

**Files:** Create `crates/sp-organize/src/{exec.rs,blank.rs}`, `crates/sp-organize/tests/exec.rs`. Modify `Cargo.toml` del crate (`lopdf`, `zip`, `sp-pdf`).

**Interfaces — Consumes:** Tasks 1–2. **Produces:**
```rust
pub struct Input { pub path: PathBuf, pub password: Option<String> }
pub fn run(qpdf: &Qpdf, op: &Operation, inputs: &[Input], output: &OutputTarget, ctx: &JobCtx)
    -> SpResult<JobOutcome>;
```

- [ ] `--show-npages` por entrada (contraseña por stdin); `plan`; página en blanco: PDF de una página generado con lopdf en el temporal (prefijo `sp-organize`); argumentos `--pages … --` y `--rotate=+90:…` sobre posiciones de salida; comprobar con `--show-npages` que cada salida tiene las páginas del plan (si no, `InvalidOutput`).
- [ ] Avisos: firmado (Review Focus 3); varias fuentes con marcadores (se pierden) o con contraseña (la copia no la tiene); recuperado con advertencias (Review Focus 2).
- [ ] Tests de integración con PDF generados (texto distinto por página para verificar orden con PDFium): unir, dividir (ZIP con nombres `-parte-N.pdf`), extraer, borrar, rotar (ángulo leído con PDFium, sumado al existente), organizar con blanco y repetidas rotadas distinto (Review Focus 4), entrada cifrada de una sola fuente conserva la protección, formulario conserva el valor de un campo, anotación conservada, **los bytes de las entradas no cambian**, salida existente → `(2)`, cancelar no deja salida, 300 páginas «each» cancelable (Review Focus 5).
- [ ] `cargo test -j 1 -p sp-organize`, clippy.

### Task 4: tarea `organize` en la app

**Files:** Create `app/src-tauri/src/organize.rs` (runner que delega en `sp_organize::run` y uno compuesto que enruta por `spec.tool`), `app/src-tauri/tests/organize_commands.rs`. Modify `commands.rs` (`KNOWN_TOOLS`, `validate_spec`), `lib.rs` (runner, localizar qpdf, prefijo `sp-organize` en el barrido), `app/src/features/jobs/store.ts` (`scrubSpec` quita también `passwords`), `app/src/ipc/types.ts`.

**Interfaces — Produces:** `JobSpec { tool: "organize", inputs, options: Operation + { passwords?: (string|null)[] }, output }`. Para `organize` solo se admiten entradas `.pdf`, con independencia de las capacidades de conversión.

- [ ] Tests: entrada no PDF rechazada; ruta UNC rechazada; `options.op` desconocida → `Unsupported`; `passwords` con longitud distinta a `inputs` → error; una tarea de unir termina con una salida; vitest: `scrubSpec` elimina `password` y `passwords`, y `usedPassword` se marca con ambos.
- [ ] Pieza compartida (contrato IPC): `cargo clippy -j 1 --workspace --all-targets -- -D warnings`, tests de la app, typecheck y vitest.

### Task 5: pantallas Unir, Dividir, Extraer y Borrar

**Files:** Create `app/src/features/organize/{store.ts,MergeScreen.tsx,SplitScreen.tsx,PagesScreen.tsx,ranges.ts}` y sus tests. Modify `features/home/tools.ts` (`disponible`, `motor: "qpdf"`), `App.tsx`, capacidades (motor `qpdf` en `get_capabilities`).

**Interfaces — Consumes:** Task 4. `ranges.ts`: `parseRanges(text, pages): number[] | null`, mismas reglas que Rust, solo para validar y previsualizar.

- [ ] Unir: lista de PDF con añadir, quitar y reordenar (arrastrar y también botones subir/bajar); mínimo 2. Dividir: `Segmented` «Por rangos» / «Una por archivo»; una caja de rangos por archivo de salida. Extraer y borrar: caja de rangos con miniaturas que reflejan la selección y se pueden pulsar.
- [ ] PDF con contraseña: se pide con `PasswordPrompt` al añadirlo.
- [ ] Tests vitest: botón deshabilitado sin archivos o con rango inválido (mensaje asociado al campo), spec enviado exacto en cada herramienta, orden reordenado reflejado, `qpdf` ausente → herramienta no disponible, arrastrar PDF a la pantalla los añade (no abre el visor).
- [ ] `pnpm -C app typecheck`, `pnpm -C app test`.

### Task 6: pantallas Rotar y Organizar (miniaturas)

**Files:** Create `app/src/features/organize/{PageGrid.tsx,RotateScreen.tsx,OrganizeScreen.tsx,pages.ts}` y tests.

**Interfaces:** `pages.ts`: estado puro `Item[]` con `move(items, from, to)`, `rotate(items, ids, delta)`, `remove`, `insertBlank(items, at)`, `toOperation(items)`.

- [ ] Miniaturas por `open_document` + URL `spdf` a ancho pequeño, cargadas solo cuando son visibles (`IntersectionObserver`); `close_document` al salir.
- [ ] Arrastrar y soltar con eventos de puntero (sin dependencia nueva); con teclado: seleccionar, mover con Alt+flechas, girar con R, borrar con Supr. Página en blanco con el tamaño de la vecina. Organizar admite añadir más PDF.
- [ ] Tests de `pages.ts` (mover, girar acumulando 360 → 0, borrar todo deshabilita guardar) y de componente (teclado, spec enviado, no más de N imágenes montadas con 500 páginas).
- [ ] typecheck, vitest.

### Task 7: cierre de fase

**Files:** Modify `README.md`, índice de planes, `THIRD_PARTY_LICENSES.md`.

- [ ] Verificación completa de AGENTS.md, con `SP_REQUIRE_QPDF=1`.
- [ ] `pnpm -C app tauri build`; tamaño del instalador; `qpdf` empaquetado funciona desde `target/release` y desde una ruta con acentos.
- [ ] App release real (CDP): unir dos PDF y organizar uno; las miniaturas se pintan.
- [ ] Repetir la medición de conexiones de `.superpowers/sdd/2026-11-28-fase4-ocr/net-report.md` (≥ 150 s, TCP y UDP de todo el árbol de procesos): WebView2 se actualiza solo.
- [ ] Lista de pruebas manuales para el usuario.
