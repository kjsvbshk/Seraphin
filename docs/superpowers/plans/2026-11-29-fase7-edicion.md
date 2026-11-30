# Fase 7 · Edición — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Editar (texto, imágenes, dibujos, formas, tapar y reescribir), firmar (dibujada, escrita, imagen), recortar, redactar con eliminación real, rellenar formularios y anotar, en local y sin tocar el original.

**Architecture:** Se amplía `sp-docops` y la herramienta de tarea `docops`. La interfaz tiene un editor de página común (imagen de la página por `spdf` y una capa de elementos en coordenadas de página) que describe lo que el usuario coloca; Rust lo aplica: Editar y Firmar con el motor de superposición de la Fase 6, Recortar con el `CropBox`, Redactar sustituyendo las páginas afectadas por su imagen, Formularios escribiendo valores y redibujando con PDFium, Anotar creando anotaciones PDF reales.

**Tech Stack:** qpdf 12.4.2, PDFium, lopdf 0.47, `image`, Rust, Tauri 2, React (SVG para la capa de elementos).

**Spec:** `docs/superpowers/specs/2026-11-27-seraphin-pdf-design.md` (§6 Editar, Firmar).

## Global Constraints

- 100 % local, sin red en ejecución. Sin dependencias nativas nuevas.
- Nunca modificar ni sobrescribir archivos del usuario: `TempWorkspace` (prefijo `sp-docops`) y `create_output`. Con error o cancelación no queda ningún archivo nuevo.
- React captura lo que el usuario coloca; nunca procesa el archivo. Rust valida cada valor que llega por IPC (números finitos, rangos, tamaños máximos) y cada ruta.
- Contraseñas: nunca en línea de órdenes, logs, errores ni conservadas. El contenido de los documentos y de lo que se escribe (texto, firmas, valores de formulario) tampoco va a logs ni a `Debug`.
- Coordenadas por IPC: puntos sobre la página **tal como la muestra el visor** (`CropBox ∩ MediaBox` con `/Rotate` aplicado), origen arriba a la izquierda.
- Entrada cifrada: se pide la contraseña y la copia conserva la protección. PDF firmado: aviso.
- Interfaz en español con tuteo, solo tokens Seraphin, manejable con teclado (mover y redimensionar con flechas; borrar con Supr); estados vacío, cargando, éxito y error.
- Verificación según AGENTS.md; `-j 1`, pruebas con `--test-threads=2`. Sin git que escriba. Finales de línea LF. `docs/examples/` no se modifica.

## Decisiones (corregibles)

- **Redactar convierte en imagen las páginas afectadas** (200 ppp, las zonas quemadas en negro). Es la forma fiable de que nada quede debajo; esas páginas pierden el texto seleccionable (se avisa y se puede pasar «PDF con OCR»). Además la copia se arma sin marcadores, metadatos, adjuntos ni etiquetado (`--empty`), para que no conserven lo tachado.
- **Tapar y reescribir** = un rectángulo opaco más texto encima. Se dice en pantalla que **no** elimina lo de debajo: para eso está Redactar.
- **Firmar** = una imagen (PNG con transparencia) colocada en una o varias páginas. La dibujada y la escrita se generan en la interfaz con un lienzo; la escrita usa una fuente cursiva del sistema. No se guardan en disco salvo que el usuario elija un archivo.
- **Anotar** crea anotaciones PDF (resaltar, subrayar, tachar, rectángulo, elipse, línea, flecha, mano alzada, nota) con apariencia; el borrador quita anotaciones existentes de esos tipos.
- **Fuente** Helvetica WinAnsi para texto nuevo; lo que no quepa se rechaza diciendo cuáles.
- Sufijos: `-editado`, `-firmado`, `-recortado`, `-redactado`, `-rellenado`, `-anotado`.

## Review Focus

1. Páginas giradas o con `CropBox`/`TrimBox` desplazados: cada elemento sale donde se ve en el editor.
2. Redactar: el texto, las imágenes, las anotaciones, los marcadores, los metadatos, los formularios y los adjuntos que contenían lo tachado **no aparecen en ningún objeto** de la salida.
3. Cambiar de PDF o de página con elementos sin aplicar: no se aplican a otro documento; se avisa antes de perderlos.
4. Formulario con casillas, opciones, listas, campos de varias líneas, con longitud máxima, de solo lectura y con nombres repetidos.
5. Imagen o firma enorme, corrupta o con orientación EXIF; texto de miles de caracteres; miles de puntos de un trazo: acotado y con mensaje claro.

---

### Task 1: elementos sobre la página (motor de Editar y Firmar)

**Files:** Create `crates/sp-docops/src/{elements.rs,picture.rs}`, `tests/elements.rs`. Modify `overlay.rs`, `watermark.rs` (mover la carga de imágenes a `picture.rs`), `op.rs`, `lib.rs`.

**Interfaces — Produces:**
```rust
pub struct Rgb(pub u8, pub u8, pub u8);            // JSON "#rrggbb"
pub struct Box2 { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }  // puntos, origen arriba-izquierda
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Element {
    Text { at: Box2, text: String, size: f32, color: Rgb },          // multilínea por \n
    Image { at: Box2, source: u32 },                                   // índice en Request::images
    Rect { at: Box2, stroke: Option<Rgb>, fill: Option<Rgb>, width: f32 },
    Ellipse { at: Box2, stroke: Option<Rgb>, fill: Option<Rgb>, width: f32 },
    Line { from: [f32; 2], to: [f32; 2], color: Rgb, width: f32, arrow: bool },
    Ink { points: Vec<[f32; 2]>, color: Rgb, width: f32 },
}
pub struct Placed { pub page: u32, pub element: Element }
DocOp::Edit { items: Vec<Placed> }, DocOp::Sign { items: Vec<Placed> }   // Sign: solo Image
```
- `Request` gana imágenes múltiples: `images: &'a [&'a Path]` (sustituye a `image`; marca de agua usa la primera).
- `overlay.rs`: `visible_boxes` admite elegir la caja de referencia: `Trim` (numerar, marca) o `Viewer` (`CropBox ∩ MediaBox`, editar y firmar).
- Topes: 2000 elementos, 20 000 puntos por trazo y 200 000 en total, texto 5000 caracteres, 50 imágenes distintas; números finitos dentro de ±20 000.
- Los elementos se pintan en el orden recibido. Una imagen repetida es un solo XObject.

- [ ] Tests: `each_element_lands_where_seen` (render diff, las cuatro rotaciones y CropBox/TrimBox desplazados), `draw_order`, `cover_hides_but_text_remains_extractable` (documenta el límite), `multiline_text`, `non_winansi_rejected`, `image_shared_once`, `limits_rejected`, `nan_rejected`, `sign_rejects_non_image`, `keeps_encryption_and_bookmarks`, `debug_never_prints_text`. Las pruebas de marca de agua siguen en verde.

### Task 2: editor de página y pantallas Editar y Firmar

**Files:** Create `app/src/features/editor/{PageEditor.tsx,ElementLayer.tsx,geometry.ts,store.ts,EditScreen.tsx,SignScreen.tsx,SignaturePad.tsx,signature.ts}` y pruebas. Modify `home/{tools.ts,nav.ts,Home.tsx,drop.ts}`, `ipc/{types.ts,client.ts}`, `App.tsx`; `app/src-tauri/src/{docops.rs,commands.rs}` y su capability para recibir la firma generada en la interfaz.

**Interfaces — Consumes:** `DocOp::Edit/Sign`, `open_document`, protocolo `spdf`. **Produces:** `PageEditor` (documento, página, elementos, herramienta activa; devuelve coordenadas en puntos) reutilizable por Tasks 3, 4 y 6; comando `save_signature_image(png_base64) -> String` (ruta en un temporal `sp-docops-sig-*` propio; PNG validado en Rust, tope 4 MB y 4000×4000; el temporal se barre al arrancar).
- `inputs = [pdf, …imágenes]`; `source` es el índice dentro de las imágenes.
- Herramientas `edit` y `sign` disponibles (`motor: "qpdf"`).
- Con elementos sin aplicar, cambiar de PDF o salir pide confirmación en la propia interfaz (sin `confirm()` del navegador).

- [ ] Tests: geometría (pantalla↔puntos con zoom y giro), colocar/mover/redimensionar/borrar con teclado, payload exacto de editar y firmar, `pending_elements_ask_before_discard`, `switching_pdf_resets`, `signature_not_persisted`, y en Rust `save_signature_rejects_non_png_and_oversize`.

### Task 3: recortar

**Files:** Create `crates/sp-docops/src/crop.rs`, `tests/crop.rs`, `app/src/features/editor/CropScreen.tsx`. Modify `op.rs`, `lib.rs`, pantallas.

**Interfaces — Produces:** `DocOp::Crop { area: Box2, pages: Option<String> }` — el área en coordenadas del visor de la página donde se dibujó; en cada página destino se recorta la misma fracción relativa. Fija `CropBox` (y ajusta `TrimBox`/`BleedBox`/`ArtBox` dentro) con `qpdf --update-from-json`; área mínima 10×10 pt.
- Se avisa: recortar oculta, no borra.

- [ ] Tests: cuatro rotaciones, mixed sizes, rango, área fuera o diminuta rechazada, enlaces y marcadores conservados, cifrado conservado; UI: payload y teclado.

### Task 4: redactar

**Files:** Create `crates/sp-docops/src/redact.rs`, `tests/redact.rs`, `app/src/features/editor/RedactScreen.tsx`. Modify `op.rs`, `lib.rs`, pantallas.

**Interfaces — Produces:** `DocOp::Redact { areas: Vec<RedactArea> }` con `RedactArea { page: u32, at: Box2 }`.
- Cada página con zonas se renderiza con PDFium a 200 ppp (tope 40 Mpx; si no cabe, menos ppp, nunca menos de 100), **con anotaciones y campos tal como se ven**, se pintan las zonas en negro sobre los píxeles (ampliadas 1 px) y se sustituye por una página nueva que solo contiene esa imagen, con el mismo tamaño visible y sin `/Rotate`.
- El documento se arma con `qpdf --empty --pages` para no arrastrar catálogo: sin marcadores, metadatos, adjuntos, etiquetado, destinos con nombre, JavaScript ni XFA. Las páginas no tachadas conservan su contenido y anotaciones; **los enlaces o acciones que apunten a una página tachada no pueden arrastrar sus objetos originales** (compruébalo).
- Formularios: si quedan campos que también tenían widgets en páginas tachadas, o cuyo nombre o valor aparece en ellas, se aplanan o se quitan (decide con experimentos; ningún valor de una página tachada puede quedar).
- Comprobación antes de entregar: ningún objeto de la salida (con flujos descomprimidos) contiene las cadenas de texto que PDFium extraía dentro de las zonas (de 4 o más caracteres y que no aparezcan legítimamente en páginas no tachadas); si las contiene, `InvalidOutput`.
- Cifrado del original: se vuelve a aplicar.
- Aviso: qué se ha perdido y que las páginas tachadas ya no tienen texto seleccionable.

- [ ] Tests (lo de Review Focus 2, buscando en todos los objetos): texto, imagen bajo la zona, anotación, valor de formulario, marcador, metadatos XMP e Info, adjunto, texto alternativo, enlace desde otra página, XObject compartido con otra página, capa oculta; rotaciones; cifrado; cancelación.

### Task 5: rellenar formularios

**Files:** Create `crates/sp-docops/src/forms.rs`, `tests/forms.rs`, `app/src/features/editor/FormsScreen.tsx`. Modify `op.rs`, `lib.rs`, `app/src-tauri` (comando `list_form_fields`).

**Interfaces — Produces:**
```rust
pub enum FieldKind { Text { multiline: bool, max_len: Option<u32> }, Checkbox, Radio { options: Vec<String> },
                     Choice { options: Vec<String>, editable: bool, multi: bool } }
pub struct Field { pub id: String, pub label: String, pub page: u32, pub kind: FieldKind,
                   pub value: Vec<String>, pub read_only: bool }
pub fn list_fields(qpdf, path, password, ctx) -> SpResult<Vec<Field>>;
DocOp::FillForm { values: BTreeMap<String, Vec<String>>, flatten: bool }
```
- Escribe `/V` (y `/AS` en casillas y opciones) y redibuja apariencias con `PdfService::redraw_form_fields`; `flatten` reutiliza el aplanado. Campos de firma y botones no se listan. XFA dinámico: rechazado como en Aplanar.
- La comprobación antes de entregar relee los valores.

- [ ] Tests: Review Focus 4, acentos, valor demasiado largo, opción inexistente, campo desconocido, solo lectura, formulario sin campos, cifrado, firmado.

### Task 6: anotar

**Files:** Create `crates/sp-docops/src/annotate.rs`, `tests/annotate.rs`, `app/src/features/editor/AnnotateScreen.tsx`. Modify `op.rs`, `lib.rs`, `app/src-tauri` (comando `page_text_rects` y `list_annotations` si hacen falta).

**Interfaces — Produces:** `DocOp::Annotate { add: Vec<Annotation>, remove: Vec<AnnotationRef> }` con tipos `highlight|underline|strikeout` (lista de `Box2`), `square|circle|line|arrow|ink` y `note` (texto). Cada una con `/AP` propio, `/F` imprimible, `/NM` y sin autor. Se escriben con `qpdf --update-from-json` (o lopdf si qpdf no puede crear objetos; justifícalo).
- Resaltar sigue las líneas de texto seleccionadas (rectángulos que da PDFium); sin texto, se dibuja la zona.

- [ ] Tests: cada tipo se ve donde toca (render con anotaciones) y sigue siendo anotación (releída con PDFium/qpdf), borrar solo las elegidas sin dejar su texto, popups, rotaciones, cifrado, firmado; UI: payload y teclado.

### Task 7: cierre de fase

- Como el cierre de la Fase 6 (verificación completa con `--test-threads=2`, corpus, `tauri build`, paquete, app release de punta a punta, red), README, licencias, índice y lista de pruebas manuales.
