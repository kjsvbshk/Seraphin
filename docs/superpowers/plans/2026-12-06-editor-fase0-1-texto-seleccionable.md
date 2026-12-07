# Editor · Fases 0 y 1 — Spike de edición de texto y texto seleccionable — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Saber con datos si se puede quitar y recomponer un párrafo con PDFium (fase 0) y poder seleccionar y copiar el texto del documento en el visor y en el editor, también tras el OCR (fase 1).

**Architecture:** El hilo actor de PDFium ya tiene abierto cada documento del visor y del editor (`doc_id`). Un mensaje nuevo le pide el texto de una página; un módulo puro de `sp-reflow` convierte los glifos de `sp_pdf::PageContent` (ya en coordenadas del visor) en líneas de palabras con su caja. React pinta esas palabras, transparentes, encima de la imagen de la página; la selección y la copia son las nativas del WebView. La fase 0 es código desechable que solo deja un informe.

**Tech Stack:** Rust (pdfium-render 0.9, `sp-pdf`, `sp-reflow`), Tauri 2, React + TypeScript, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-06-editor-unificado-design.md` (§4.1, §5.1, §5.6, §6).

## Global Constraints

- 100 % local, sin red. Sin dependencias externas nuevas (`sp-reflow` es del propio workspace).
- React presenta; no procesa archivos. Rust valida todo lo que llega por IPC (`doc_id` conocido, índice de página dentro del documento).
- El texto del documento nunca va a logs, a `Debug` ni a mensajes de error.
- PDFium solo se usa en su hilo actor (`app/src-tauri/src/pdf_actor.rs`).
- Coordenadas por IPC: puntos sobre la página como la enseña el visor, origen arriba a la izquierda.
- Comando con nombre y contrato tipado; su permiso se añade en `build.rs`, `capabilities/default.json` y `tests/config.rs` igual que `page_text_rects`.
- Interfaz en español con tuteo, solo tokens Seraphin (`app-*`, `brand-*`), manejable con teclado.
- Nunca modificar `docs/examples/` ni archivos del usuario.
- Verificación según `AGENTS.md`: `-j 1`, pruebas con `--test-threads=2`. `sp-reflow` es pieza compartida: `cargo clippy --workspace` y pruebas de `sp-convert`. Git lo lleva el usuario: **ningún paso hace commit**.
- Finales de línea LF.

## Review Focus

1. Página girada (`/Rotate` 90/180/270) o con `CropBox` desplazado: la palabra seleccionable queda exactamente sobre la palabra dibujada.
2. Página enorme en texto (decenas de miles de palabras): la respuesta está acotada y la interfaz no se congela.
3. Fuente sin mapa Unicode (caracteres `U+FFFD`): no se ofrece texto basura para copiar.
4. Cambiar de página, de zoom o de pestaña con una petición en curso: no se pinta el texto de otra página ni de otro documento.
5. En el editor, seleccionar texto no debe mover ni deseleccionar elementos, y dibujar con una herramienta no debe seleccionar texto.

---

## Fase 0 — Spike

### Task 0: ¿se puede quitar y recomponer un párrafo con PDFium?

**Files:**
- Create (desechable, se borra al terminar la tarea): `crates/sp-pdf/examples/spike_edit_text.rs`
- Create: `docs/superpowers/specs/2026-12-06-spike-edicion-texto.md` (el informe; es lo único que queda)

**Interfaces — Produces:** el informe, con una tabla por PDF y una recomendación (seguir con el enfoque A de la spec §4.1, o replantear).

- [ ] **Step 1:** Escribir el ejemplo. Recibe `<entrada.pdf> <página> <salida.pdf>`. Con pdfium-render (comprobar los nombres exactos en la documentación de la versión fijada en `Cargo.lock`; no fiarse de la memoria): abre el documento, agrupa en párrafos los objetos de texto de la página (basta por cercanía vertical para el spike), quita los del primer párrafo de más de dos líneas, crea objetos de texto nuevos con el mismo contenido cambiando una palabra por otra más larga y partiendo líneas al ancho original, regenera el contenido de la página y guarda en `<salida.pdf>`. Probar dos variantes de fuente: (a) la fuente del objeto original, (b) una de las 14 estándar.
- [ ] **Step 2:** Ejecutarlo sobre copias en el scratchpad de cada PDF de `docs/examples/` y de 10 PDFs variados del corpus (texto de Word, de LibreOffice, de navegador, con columnas, con tablas, girado, cifrado, firmado, etiquetado, con OCR). Run: `cargo run -j 1 -p sp-pdf --example spike_edit_text -- <in> 1 <out>`.
- [ ] **Step 3:** Para cada salida, medir y anotar: ¿abre?, ¿el resto de la página se ve igual? (render a 96 ppp de original y copia, diferencia fuera de la caja del párrafo), ¿el texto viejo ya no sale en `page_text`?, ¿el nuevo se extrae bien?, ¿se conservan marcadores, enlaces, formularios y cifrado?, tamaño del archivo antes/después, y con la variante (a) qué pasa cuando la letra nueva no está en el subconjunto.
- [ ] **Step 4:** Escribir el informe: tabla de resultados, qué granularidad tienen los objetos de texto (¿uno por línea?, ¿por palabra?), cómo guarda PDFium (¿reescribe todo?), límites encontrados y recomendación. Si menos de 7 de cada 10 PDFs salen bien, proponer la alternativa (cirugía con lopdf o recurso a tapar y reescribir).
- [ ] **Step 5:** Borrar `crates/sp-pdf/examples/spike_edit_text.rs`. Run: `cargo fmt --check` → sin cambios. **Parar y enseñar el informe al usuario** antes de planificar la fase 8.

---

## Fase 1 — Texto seleccionable

### Task 1: de glifos a líneas de palabras (`sp-reflow`)

**Files:**
- Create: `crates/sp-reflow/src/selection.rs`
- Modify: `crates/sp-reflow/src/lib.rs` (declarar el módulo y exportar)
- Test: `crates/sp-reflow/tests/selection.rs`

**Interfaces — Consumes:** `sp_pdf::Glyph`, `crate::{words, lines}`.
**Produces:**
```rust
/// Palabras de una página que se pueden devolver de una vez.
pub const MAX_SELECTABLE_WORDS: usize = 20_000;

#[derive(Clone, PartialEq, serde::Serialize)]   // Debug a mano: nunca imprime `text`
pub struct SelectableWord { pub text: String, pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

#[derive(Clone, PartialEq, Default, serde::Serialize)]
pub struct SelectableText {
    /// De arriba abajo; en cada línea, de izquierda a derecha.
    pub lines: Vec<Vec<SelectableWord>>,
    /// Había más de `MAX_SELECTABLE_WORDS`.
    pub truncated: bool,
}

pub fn selectable_text(glyphs: &[Glyph]) -> SelectableText;
```
(`serde` con `derive` ya está en el workspace; si `sp-reflow` no lo declara, añadirlo desde `workspace.dependencies`.)

- [ ] **Step 1: pruebas que fallan** (glifos sintéticos construidos a mano, como en las pruebas actuales del crate):
  - `words_keep_text_and_box`: glifos de «Hola mundo» en una línea → `lines == [[Hola, mundo]]`, cada caja es la unión de las de sus glifos (±0,01).
  - `two_lines_top_to_bottom`: dos líneas → dos entradas, la de menor `y` primero.
  - `unreadable_words_dropped`: una palabra con algún `U+FFFD` no sale; las demás sí.
  - `rotated_text_keeps_its_box`: glifos con `rotation_deg = 90` → salen con su caja tal cual.
  - `truncates_at_limit`: `MAX_SELECTABLE_WORDS + 5` palabras → `truncated == true` y exactamente `MAX_SELECTABLE_WORDS` devueltas.
  - `empty_page`: sin glifos → `lines` vacío, `truncated == false`.
  - `debug_never_prints_text`: `format!("{:?}", word)` no contiene el texto.
- [ ] **Step 2:** Run: `cargo test -j 1 -p sp-reflow --test selection -- --test-threads=2` → FAIL (no existe `selectable_text`).
- [ ] **Step 3:** Implementar `selectable_text` con `lines(words(glyphs))`, ordenando las líneas por `bbox.y0` y descartando palabras con caracteres ilegibles (`U+FFFD`, `U+FFFE`, `U+FFFF`, de control).
- [ ] **Step 4:** Run: la misma orden → PASS. Run: `cargo clippy -j 1 --workspace --all-targets -- -D warnings` y `cargo test -j 1 -p sp-convert -- --test-threads=2` → limpios.

### Task 2: el actor de PDFium y el comando `page_text`

**Files:**
- Modify: `app/src-tauri/Cargo.toml` (dependencia `sp-reflow = { path = "../../crates/sp-reflow" }`)
- Modify: `app/src-tauri/src/pdf_actor.rs` (mensaje `Req::PageText` y `PdfHandle::page_text`)
- Modify: `app/src-tauri/src/commands.rs` (comando), `src/lib.rs` (registrarlo), `build.rs`, `capabilities/default.json`, `tests/config.rs`
- Test: junto a las pruebas actuales de `pdf_actor.rs` y `commands.rs`

**Interfaces — Consumes:** `sp_reflow::{selectable_text, SelectableText}`, `PdfDoc::extract_page_without_images`.
**Produces:**
```rust
impl PdfHandle {
    /// El texto seleccionable de la página `index` (base 0) de un documento abierto.
    pub fn page_text(&self, doc_id: &str, index: usize) -> SpResult<SelectableText>;
}

#[tauri::command]
pub async fn page_text(state: State<'_, AppState>, doc_id: String, page: u32) -> Result<SelectableText, SpError>;
// `page` en base 0, como `pageUrl`. `doc_id` desconocido o página fuera de rango → `Unsupported`
// con mensaje para el usuario, sin detalle del documento.
```

- [ ] **Step 1: pruebas que fallan** (con los PDFs sintéticos de `sp-pdf` `test-util`, como las pruebas vecinas):
  - `page_text_returns_words_in_viewer_space`: PDF de una página con «Hola» en posición conocida → una palabra `Hola` cuya caja coincide (±1 pt) con la esperada en coordenadas del visor.
  - `page_text_rotated_page`: la misma página con `/Rotate 90` → la caja corresponde a la página ya girada.
  - `page_text_cropped_page`: con `CropBox` desplazado → la caja está relativa al recorte.
  - `page_text_unknown_doc_or_page`: `doc_id` inventado y página fuera de rango → `ErrorCode::Unsupported`.
  - `page_text_scanned_page_is_empty`: página que es solo una imagen → `lines` vacío.
  - en `tests/config.rs`: `page_text` está en la lista de comandos permitidos.
- [ ] **Step 2:** Run: `cargo test -j 1 -p seraphin-pdf-app page_text -- --test-threads=2` → FAIL.
- [ ] **Step 3:** Implementar: `Req::PageText { doc_id, index, reply }` atendido en el actor (una petición por página, como `PageNeedsOcr`); el comando llama a `PdfHandle::page_text` dentro de `spawn_blocking`. Sin `tracing` del contenido.
- [ ] **Step 4:** Run: la misma orden → PASS. Run: `cargo clippy -j 1 -p seraphin-pdf-app --all-targets -- -D warnings`, `cargo fmt --check` → limpios.

### Task 3: cliente IPC y caché del texto por página

**Files:**
- Modify: `app/src/ipc/types.ts`, `app/src/ipc/client.ts`, `app/src/ipc/client.test.ts`
- Create: `app/src/features/text/usePageText.ts`, `app/src/features/text/usePageText.test.ts`

**Interfaces — Produces:**
```ts
// types.ts
export interface SelectableWord { text: string; x: number; y: number; w: number; h: number }
export interface SelectableText { lines: SelectableWord[][]; truncated: boolean }
// client.ts
export function pageText(docId: string, page: number): Promise<SelectableText>;   // page base 0
// usePageText.ts
export type PageTextState = { status: "loading" } | { status: "ready"; text: SelectableText } | { status: "error" };
/** El texto de una página; `undefined` mientras `docId` falte o `enabled` sea falso. */
export function usePageText(docId: string | undefined, page: number, enabled?: boolean): PageTextState | undefined;
/** Olvida lo guardado de un documento (al cerrarlo). */
export function forgetPageText(docId: string): void;
```
Caché en memoria por `docId:page`, con un máximo de 40 páginas (se olvida la usada hace más tiempo).

- [ ] **Step 1: pruebas que fallan:** `pageText` invoca `page_text` con `{ docId, page }`; `usePageText` pasa de `loading` a `ready`; dos componentes con la misma página hacen **una** sola llamada; al cambiar `page` antes de que llegue la respuesta, la respuesta vieja no se entrega; un error da `status: "error"` y no se guarda; `forgetPageText` obliga a pedir otra vez; con 41 páginas distintas la primera se vuelve a pedir.
- [ ] **Step 2:** Run: `pnpm -C app vitest run src/ipc src/features/text` → FAIL.
- [ ] **Step 3:** Implementar. Llamar a `forgetPageText` donde el visor y el almacén de Organizar cierran un documento (`closeDocument`).
- [ ] **Step 4:** Run: la misma orden → PASS; `pnpm -C app typecheck` → limpio.

### Task 4: la capa de texto

**Files:**
- Create: `app/src/features/text/TextLayer.tsx`, `app/src/features/text/TextLayer.test.tsx`

**Interfaces — Consumes:** `SelectableText`. **Produces:**
```tsx
export interface TextLayerProps {
  text: SelectableText;
  /** Píxeles CSS por punto. */
  scale: number;
  /** Si no, se ve pero no responde al ratón (el editor con una herramienta de dibujo). */
  selectable: boolean;
}
export function TextLayer(props: TextLayerProps): JSX.Element;
```
Decisiones que fija este plan:
- Un `<div>` por línea y un `<span>` por palabra, posición absoluta en `x·scale`, `y·scale`; `font-size = h·scale`; el ancho se ajusta con `transform: scaleX(...)` midiendo el ancho natural de la palabra una vez por palabra y escala (medición en un lienzo, memorizada).
- Texto con `color: transparent`; la selección usa `::selection` con `brand-wine` translúcido (token, no color crudo).
- Entre palabras de una línea va un espacio de texto y cada línea acaba en salto, para que lo copiado conserve espacios y renglones.
- `aria-hidden="true"`: es un duplicado visual; la página ya tiene su etiqueta. `user-select: text` solo con `selectable`; si no, `pointer-events: none`.
- Con `truncated`, nada más que lo recibido (el aviso lo da quien la usa).

- [ ] **Step 1: pruebas que fallan:** cada palabra se pinta en su sitio para `scale = 2`; el `textContent` de dos líneas es `"Hola mundo\nAdiós\n"`; con `selectable = false` la capa tiene `pointer-events: none`; no hay ninguna clase de color crudo de Tailwind (solo tokens); `aria-hidden` presente.
- [ ] **Step 2:** Run: `pnpm -C app vitest run src/features/text/TextLayer.test.tsx` → FAIL.
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** Run: la misma orden → PASS.

### Task 5: seleccionar y copiar en el visor

**Files:**
- Modify: `app/src/features/viewer/PageList.tsx` (cada página visible pasa a ser un contenedor con su `<img>` y su `TextLayer`)
- Modify: `app/src/features/viewer/keys.ts`, `keys.test.ts`, `Viewer.tsx` (Ctrl+A), `Toolbar.tsx` (aviso)
- Test: `app/src/features/viewer/PageList.test.tsx` (nuevo), `Toolbar.test.tsx`

**Interfaces — Consumes:** `usePageText`, `TextLayer`.

Comportamiento:
- Solo las páginas montadas (las visibles ± overscan) piden su texto.
- Arrastrar selecciona; doble clic, la palabra; Ctrl+C copia (nativo). **Ctrl+A** selecciona todo el texto de la página actual (acción nueva `selectPage` en `viewerKeyAction`; no actúa si el foco está en un campo de texto).
- El contenedor de páginas deja de tener `draggable` y la imagen sigue con `draggable={false}` y `pointer-events: none` para no interferir con la selección.
- Si la página actual está lista y no tiene ninguna palabra, la barra enseña «Esta página es una imagen: no tiene texto que seleccionar. Puedes dárselo con PDF con OCR.» (`role="status"`). Con `truncated`: «Esta página tiene muchísimo texto: solo se puede seleccionar una parte.»
- Si el texto no se pudo leer (`error`), la página se ve igual que hoy, sin capa.

- [ ] **Step 1: pruebas que fallan:** una página visible pide `pageText(docId, i)` y pinta sus palabras; una no visible no lo pide; al cambiar el zoom las posiciones siguen la nueva escala; `viewerKeyAction({ key: "a", ctrlKey: true })` → `{ type: "selectPage" }` y `undefined` con `targetTag: "INPUT"`; el aviso de página sin texto aparece solo con cero palabras; con error no hay capa ni aviso.
- [ ] **Step 2:** Run: `pnpm -C app vitest run src/features/viewer` → FAIL.
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** Run: la misma orden → PASS; `pnpm -C app typecheck` → limpio.

### Task 6: seleccionar y copiar en el editor de página

**Files:**
- Modify: `app/src/features/editor/PageEditor.tsx`
- Test: `app/src/features/editor/screens.test.tsx` (o un `PageEditor.test.tsx` nuevo si ese archivo no monta `PageEditor` directamente)

**Interfaces — Consumes:** `usePageText(docId, current - 1)`, `TextLayer`.

Comportamiento:
- La capa va entre la imagen y `ElementLayer` (los elementos colocados quedan por encima y siguen recibiendo el ratón).
- `selectable` solo con `tool === "select"`. La superficie conserva `select-none` para todo lo demás; la capa lo levanta para sí misma.
- Con `tool === "select"`, pulsar sobre una palabra **no** llama a `onSelect(null)` hasta soltar sin haber arrastrado (así empezar una selección de texto no deselecciona el elemento elegido, y un clic simple sigue deseleccionando).
- Con una herramienta de dibujo, arrastrar dibuja y no selecciona texto.
- Vale para todas las pantallas que usan `PageEditor` (Editar, Firmar, Recortar, Redactar, Anotar).

- [ ] **Step 1: pruebas que fallan:** con `tool="select"` la capa es seleccionable y con `tool="box"` no; un arrastre que empieza sobre una palabra con `tool="select"` no llama a `onSelect`; un clic simple sobre la página sí llama a `onSelect(null)`; con `tool="box"` el arrastre sigue llamando a `onCreate`; los elementos colocados siguen por encima (orden en el DOM).
- [ ] **Step 2:** Run: `pnpm -C app vitest run src/features/editor` → FAIL (solo las nuevas).
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** Run: `pnpm -C app vitest run` (todo `app/`) y `pnpm -C app typecheck` → PASS.

### Task 7: cierre de la fase 1

- [ ] **Step 1:** Verificación completa de `AGENTS.md`: `cargo fmt --check`; `cargo clippy -j 1 --workspace --all-targets -- -D warnings`; pruebas de todos los paquetes con `--test-threads=2`; `pnpm -C app typecheck`; `pnpm -C app vitest run`; `pnpm -C app build`; corpus (`cargo run -j 1 -p sp-corpus --release`); `pnpm -C app tauri build`.
- [ ] **Step 2:** Prueba a mano con la app compilada, anotando el resultado de cada una: (1) un PDF de texto: seleccionar y pegar en el Bloc de notas conserva espacios y renglones; (2) un PDF escaneado: aviso de página sin texto; (3) el mismo tras «PDF con OCR»: se selecciona; (4) una página girada: la selección cae sobre las palabras; (5) en Editar, con «Seleccionar»: se selecciona texto sin mover elementos, y con «Rectángulo» se dibuja sin seleccionar.
- [ ] **Step 3:** Resumen para el usuario: archivos cambiados, decisiones, pruebas ejecutadas (y las que no), riesgos.
