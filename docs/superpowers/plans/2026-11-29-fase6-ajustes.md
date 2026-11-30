# Fase 6 · Seguridad y ajustes de documento — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Proteger y desbloquear con contraseña, aplanar, numerar páginas, marca de agua (texto o imagen) y comprimir (normal y fuerte) un PDF, en local y sin tocar el original.

**Architecture:** Crate nuevo `sp-docops`. qpdf (ya incluido) hace el cifrado, el aplanado, la escritura final y la superposición: los números y la marca de agua se generan como un PDF aparte con lopdf y se aplican con `--overlay`, sin reescribir el documento del usuario con lopdf. Solo comprimir modifica objetos del documento (imágenes) con lopdf, sobre una copia temporal. La app añade la herramienta de tarea `docops`.

**Tech Stack:** qpdf 12.4.2, lopdf 0.47, `image` 0.25, Rust, Tauri 2, React.

**Spec:** `docs/superpowers/specs/2026-11-27-seraphin-pdf-design.md` (§6 Editar, Firmar y seguridad, Comprimir; §8).

## Global Constraints

- 100 % local, sin red en ejecución. Sin dependencias nativas nuevas.
- Nunca modificar ni sobrescribir archivos del usuario: se escribe en un `TempWorkspace` (prefijo `sp-docops`) y se entrega con `create_output`. Con error o cancelación no queda ningún archivo nuevo.
- Contraseñas: nunca en la línea de órdenes, en logs, en informes, en mensajes de error ni conservadas para «Reintentar».
- Rutas validadas en Rust (también la imagen de la marca de agua); capabilities sin permisos nuevos.
- qpdf solo a través de `sp_organize::Qpdf::run`; su salida no va a logs.
- Márgenes de numeración 10/30/60 pt; 6 posiciones; fuente de 12 pt. Comprimir: dos niveles, normal y fuerte.
- Interfaz en español con tuteo, solo tokens Seraphin, manejable con teclado; estados vacío, cargando, éxito y error.
- Verificación según AGENTS.md; `-j 1`. Sin git que escriba (lo hace el usuario): no hay pasos de commit. Finales de línea LF.
- `docs/examples/` no se modifica.

## Decisiones (corregibles)

- **Desbloquear exige una contraseña que el PDF reconozca.** Un PDF que abre sin contraseña pero tiene restricciones pide la de propietario (spec: «con la contraseña conocida, no para romperla»).
- **Proteger:** AES-256, la misma contraseña para abrir y para permisos, sin restricciones adicionales; 1–127 bytes UTF-8.
- **Entrada cifrada** en aplanar, numerar, marca de agua y comprimir: se pide la contraseña y la copia conserva la protección del original.
- **Fuente** Helvetica sin incrustar (codificación WinAnsi). Texto de marca de agua con caracteres fuera de WinAnsi: se rechaza diciendo cuáles.
- **Comprimir:** normal = imágenes limitadas a 180 ppp y JPEG 78; fuerte = 110 ppp y JPEG 55. Si la copia no sale más pequeña, no se entrega nada y se dice.
- Sufijos: `-protegido`, `-desbloqueado`, `-aplanado`, `-numerado`, `-marca-de-agua`, `-comprimido`.
- Un PDF por tarea.

## Review Focus

1. Contraseña con espacios, comillas, `@`, `%`, acentos o japonés: abre el resultado con esa misma contraseña; con salto de línea o de más de 127 bytes se rechaza antes de lanzar nada.
2. Páginas con `/Rotate` 90/180/270 y `CropBox` desplazado: el número y la marca de agua salen donde se pidió **según se ve la página**.
3. PDF firmado: se procesa y se avisa de que la firma deja de valer en la copia.
4. Imágenes con máscara (`SMask`, `Mask`), CMYK, indexadas, de 1 bit o con `Decode`: comprimir las deja intactas antes que estropearlas.
5. Formulario con valores con acentos y enlaces: aplanar conserva lo que se veía y los enlaces siguen funcionando.

---

### Task 1: crate `sp-docops` — inspeccionar, proteger, desbloquear, aplanar

**Files:** Create `crates/sp-docops/{Cargo.toml,src/{lib.rs,op.rs,inspect.rs,secure.rs,deliver.rs}}`, `crates/sp-docops/tests/{common/mod.rs,secure.rs}`. Modify `crates/sp-organize/src/{lib.rs,exec.rs}` solo si hace falta exportar la entrega o la detección de firma (sin cambiar su comportamiento).

**Interfaces — Produces:**
```rust
#[derive(Deserialize)] #[serde(tag = "op", rename_all = "snake_case")]
pub enum DocOp {                      // Debug a mano: nunca imprime contraseñas
    Protect { new_password: String },
    Unlock,
    Flatten,
    PageNumbers(PageNumbers),         // Task 2
    Watermark(Watermark),             // Task 3
    Compress { level: Level },        // Task 4
}
pub struct Request<'a> { pub input: &'a Path, pub password: Option<&'a str>, pub image: Option<&'a Path> }
pub fn run(qpdf: &Qpdf, op: &DocOp, req: &Request, output: &OutputTarget, ctx: &JobCtx) -> SpResult<JobOutcome>;
pub(crate) struct Facts { pub pages: u32, pub encrypted: bool, pub opens_without_password: bool, pub owner_password: bool, pub signed: bool }
pub(crate) fn inspect(qpdf, path, password, ctx) -> SpResult<Facts>;
```
Variantes aún no implementadas devuelven `Unsupported` hasta su tarea.

- Protect: `--encrypt` con la sintaxis de 12.x para clave de usuario, propietario y 256 bits, todo por `@-`. Entrada ya cifrada: hace falta su contraseña; la copia queda solo con la nueva.
- Unlock: `--decrypt`. Entrada sin cifrar → `Unsupported` «Este PDF no está protegido.». Contraseña ausente o errónea, o de usuario en un PDF que ya abre sin ella → `Password` (en el segundo caso, con detalle «Para quitar las restricciones hace falta la contraseña de propietario.»).
- Flatten: `--generate-appearances --flatten-annotations=all`; cifrado conservado (entrada principal). Si `generate-appearances` pierde caracteres acentuados de un campo, cambia a la vía que los conserve (PDFium `flatten`) y dilo en el informe.
- Todas: validar que la salida tiene las mismas páginas antes de entregar (`InvalidOutput`); aviso de firma.

- [ ] Tests (rojo primero), releyendo con PDFium: `protect_then_opens_only_with_password`, `protect_with_hostile_password` (Review Focus 1), `protect_rejects_newline_and_too_long`, `unlock_removes_password`, `unlock_unencrypted_is_rejected`, `unlock_wrong_password`, `unlock_owner_only_requires_owner_password`, `flatten_keeps_accented_field_value` (texto en la página y sin campos), `flatten_keeps_links`, `flatten_keeps_encryption`, `signed_input_warns`, `debug_never_prints_password`, `errors_never_contain_password`, `cancel_leaves_no_output`, `never_overwrites`.
- [ ] Implementar. `cargo test -j 1 -p sp-docops` (y `-p sp-organize` si se tocó), clippy de lo tocado, `cargo fmt --check`.

### Task 2: numerar páginas (motor de superposición)

**Files:** Create `crates/sp-docops/src/{overlay.rs,numbers.rs,winansi.rs}`, `tests/numbers.rs`.

**Interfaces — Produces:**
```rust
pub enum Position { TopLeft, TopCenter, TopRight, BottomLeft, BottomCenter, BottomRight }
pub enum Margin { Small, Medium, Large }          // 10, 30, 60 pt
pub enum Format { Number, OfTotal }               // «3», «3 de 12»
pub struct PageNumbers { pub position: Position, pub margin: Margin, pub format: Format,
                         pub start: u32 /*1*/, pub pages: Option<String> /*rangos; None = todas*/ }
pub(crate) struct StampPage { pub target: u32, pub content: Vec<u8> }  // operadores sobre la caja visible
pub(crate) fn visible_boxes(qpdf, path, password, ctx) -> SpResult<Vec<VisibleBox>>; // TrimBox→CropBox→MediaBox y /Rotate
pub(crate) fn apply_overlay(qpdf, req, pages: &[StampPage], boxes, resources, output_tmp, ctx) -> SpResult<()>;
```
- El PDF de superposición tiene una página por página de destino, del tamaño **tal como se ve** (ancho/alto intercambiados con 90/270), sin `/Rotate`; se aplica con `qpdf --overlay ov.pdf --from=1-z --to=<páginas> --`.
- El primer número es `start` en la primera página elegida; las elegidas se numeran seguidas. «de N» usa el último número que se pone. Rangos con `sp_organize::parse_ranges`; repetidos cuentan una vez.
- Anchos de Helvetica (AFM) para centrar y alinear a la derecha; texto negro, 12 pt.

- [ ] Tests: `six_positions_land_inside_margin` (posición de los glifos con PDFium, tolerancia 2 pt), `margins_10_30_60`, `rotated_and_cropped_pages` (Review Focus 2: las cuatro rotaciones y CropBox desplazado, comprobado sobre el render o las coordenadas visibles), `mixed_page_sizes`, `range_and_start`, `of_total`, `keeps_bookmarks_links_and_encryption`, `signed_input_warns`, `bad_range_is_rejected`.
- [ ] Implementar y verificar como en la Task 1.

### Task 3: marca de agua

**Files:** Create `crates/sp-docops/src/watermark.rs`, `tests/watermark.rs`.

**Interfaces — Consumes:** `apply_overlay`, `visible_boxes`, `winansi`. **Produces:**
```rust
pub enum Ink { Gray, Black, Red, Wine }            // Wine = #722f38
pub enum Layout { Center, Tile }
pub struct Watermark { pub content: Content, pub layout: Layout, pub angle: u16 /*0|45*/,
                       pub opacity: u8 /*10–100*/, pub pages: Option<String> }
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Content { Text { text: String, size_pt: f32 /*12–200*/, ink: Ink },
                   Image { width_percent: u8 /*10–100 del ancho visible*/ } }  // la imagen es Request::image
```
- Va encima del contenido. Opacidad con `ExtGState` (`/ca`, `/CA`). Texto: una línea, 1–100 caracteres. Imagen PNG/JPEG: XObject Flate RGB con `SMask` si tiene alfa (JPEG puede ir como `DCTDecode` tal cual si es RGB o gris sin rotación EXIF; con EXIF, decodificar y orientar); tope 40 megapíxeles; una sola copia del XObject compartida por todas las páginas.
- Valores fuera de rango → `Unsupported` con mensaje en español.

- [ ] Tests: `text_appears_on_chosen_pages`, `accents_ok_and_cjk_rejected`, `opacity_and_angle_in_stamp`, `tile_covers_page`, `image_with_alpha_keeps_transparency`, `jpeg_with_exif_orientation`, `image_shared_once` (tamaño de salida no crece por página), `rotated_page` (Review Focus 2), `huge_image_rejected`, `missing_image_rejected`, `keeps_encryption`.
- [ ] Implementar y verificar.

### Task 4: comprimir

**Files:** Create `crates/sp-docops/src/{compress.rs,images.rs}`, `tests/compress.rs`. Modify `crates/sp-pdf/src/{lib.rs,text_layer.rs}` para exponer la carga con comprobaciones de fidelidad y el guardado de `LayeredPdf` a quien quiera editar objetos (sin cambiar el comportamiento del OCR).

**Interfaces — Produces:** `pub enum Level { Normal, Strong }`.
- Pasos: (1) inspeccionar; si está cifrado, `qpdf --decrypt` a temporal; (2) recomprimir imágenes con lopdf sobre esa copia; (3) pasada final de qpdf (`--object-streams=generate --recompress-flate --compression-level=9 --remove-unreferenced-resources=auto`) y, si estaba cifrado, `--copy-encryption=<original>` con su contraseña por `@-`; (4) validar páginas y tamaño.
- Imagen candidata: XObject Image de 8 bits, DeviceRGB/DeviceGray (o ICCBased de 1/3 componentes), filtro `DCTDecode` o `FlateDecode` (sin predictores raros que no sepas deshacer), sin `Mask`, `Decode` ni `ImageMask`; con `SMask` solo si no cambias sus dimensiones. Todo lo demás se deja (Review Focus 4).
- Tope de píxeles: `ppp × lado largo en pulgadas de la mayor página que la usa`. Nunca ampliar. Sustituir solo si el flujo nuevo es al menos un 10 % menor.
- Si lopdf no puede cargar el documento con fidelidad, se omite el paso 2 y se avisa «Solo se pudo optimizar la estructura; las imágenes quedan igual.».
- Resultado no menor que el original → `Unsupported` con detalle «Este PDF ya está bien comprimido: no se generó ninguna copia.».
- Aviso de éxito con «De X MB a Y MB.».
- Límites: entrada máxima la de `check_layer_input_size`; píxeles decodificados acotados por imagen; cancelable entre imágenes.

- [ ] Tests: `large_photo_shrinks_and_keeps_page_count`, `strong_smaller_than_normal`, `text_unchanged`, `skips_cmyk_indexed_mask_decode` (bytes del flujo idénticos), `smask_keeps_dimensions`, `already_small_gives_error_and_no_file`, `keeps_encryption_and_bookmarks`, `signed_input_warns`, `damaged_input`, `cancel_leaves_no_output`. Además, ejecutar la compresión sobre copias temporales de los PDF del corpus en `target/corpus` (si los hay) y anotar tamaños y que abren con las mismas páginas.
- [ ] Implementar; verificar `sp-docops`, `sp-pdf` y dependientes de `sp-pdf` (pieza compartida: `cargo clippy -j 1 --workspace --all-targets -- -D warnings`, tests de `sp-ocr` y `sp-convert`).

### Task 5: adaptador en la app

**Files:** Create `app/src-tauri/src/docops.rs`, `tests/docops_commands.rs`. Modify `app/src-tauri/src/{lib.rs,commands.rs,organize.rs}` (`KNOWN_TOOLS`, `RoutingRunner`, prefijo `sp-docops` en el barrido), `Cargo.toml`.

**Interfaces — Consumes:** `sp_docops::{DocOp, Request, run}`. **Produces:** herramienta `"docops"`; `inputs = [pdf]`, o `[pdf, imagen]` solo para marca de agua de imagen; `options = { op, …campos, password?: string }`.
- `validate_spec`: número de entradas según la operación; `inputs[0]` PDF; imagen `png`/`jpg`; mismas comprobaciones de disco local; operación y valores validados antes de encolar.
- Contraseñas fuera de logs y de `JobView.spec`.

- [ ] Tests: `routes_docops`, `rejects_wrong_input_count`, `rejects_non_image_watermark`, `rejects_network_path`, `bad_op_rejected_before_enqueue`, `missing_qpdf_engine_unavailable`, `convert_and_organize_still_route`.
- [ ] Verificar: contratos IPC → `cargo clippy -j 1 --workspace` y tests de la app.

### Task 6: pantallas

**Files:** Create `app/src/features/docops/{ProtectScreen,UnlockScreen,FlattenScreen,CompressScreen,NumbersScreen,WatermarkScreen}.tsx`, `operation.ts`, `options.ts`, tests. Modify `features/home/{tools.ts,nav.ts,Home.tsx,drop.ts}`, `features/jobs/store.ts` (`scrubSpec`/`hasSecret` también `new_password`), `App.tsx`, `ipc/types.ts`; `features/viewer` (el «de N» no se parte).

- Herramientas disponibles: `protect`, `unlock`, `flatten`, `compress`, `page-numbers`, `watermark`, con `motor: "qpdf"`.
- Proteger pide la contraseña dos veces y no deja enviar si no coinciden; campos `type="password"` con opción de mostrar; se vacían al enviar.
- Numerar y marca de agua: vista previa aproximada sobre la miniatura de la primera página elegida (reutiliza las miniaturas de `organize`), rotulada «Vista aproximada».
- Reutiliza los componentes y el flujo de tarea de `features/organize/parts.tsx` (muévelos a un sitio común solo si hace falta).
- Aviso flotante (`App.tsx`): se cierra al cambiar de pantalla y no tapa el botón principal de las pantallas de herramienta.

- [ ] Tests (vitest): `protect_mismatch_disables_submit`, `password_not_kept_in_store`, `unlock_password_error_shows_field_message`, `compress_sends_level`, `numbers_sends_options`, `watermark_image_sends_two_inputs`, `tool_tiles_available_and_hidden_without_qpdf`, `notice_clears_on_navigation`.
- [ ] Verificar `pnpm -C app typecheck`, `vitest`, `pnpm -C app build`.

### Task 7: cierre de fase

- Verificación completa de AGENTS.md con `SP_REQUIRE_QPDF=1`, `SP_REQUIRE_TESSERACT=1`, `SP_REQUIRE_LIBREOFFICE=1`; corpus; `pnpm -C app tauri build`; comprobar el paquete (sin `*.dmp`).
- App release: las seis herramientas de punta a punta con copias en una ruta con acentos; resultados revisados abriéndolos; capturas.
- Repetir la medición de red (`.superpowers/sdd/2026-11-28-fase4-ocr/net-report.md`).
- README, licencias, índice; lista de pruebas manuales.
