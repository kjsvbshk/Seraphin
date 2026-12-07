# Editor, fase 6: todo en una copia — plan de implementación

> **Para quien lo ejecute:** superpowers:executing-plans, tarea a tarea, con TDD.

**Objetivo:** que «Guardar copia» del editor aplique de una vez páginas (añadir en blanco,
duplicar, quitar, reordenar), elementos, marca de agua, números de página y marcado, y que todo
ello se elija desde la cinta.

**Arquitectura:** una operación nueva `compose` en `sp-docops` que encadena pasos ya existentes
(`sp_organize::Operation::Organize` y `DocOp`s) sobre archivos temporales y entrega solo el último.
Cada paso se comprueba como hoy (`deliver::check`); el original no se toca. `src-tauri` solo
traduce. El frontend arma los pasos desde el almacén del editor.

**Spec:** `docs/superpowers/specs/2026-12-06-editor-unificado-design.md` §4.3, §5.4 y §6 (fila 6).

**Orden respecto al spec (decisión):** la fila 6 se adelanta a la 4 y la 5 porque el marcado, la
marca de agua y la firma dentro del editor solo pueden salir en la misma copia con `compose`.

## Restricciones globales

- Nunca se modifica el archivo del usuario; los intermedios viven en un `TempWorkspace` y se borran.
- Contenido del documento y contraseñas fuera de logs, `Debug` y errores.
- Rutas por IPC canonicalizadas y validadas en Rust. Sin dependencias nuevas.
- Orden fijo de los pasos: páginas → elementos → marca de agua → números → anotaciones.
- `compose` con un solo paso se comporta como ese paso (mismos avisos); el sufijo es `-editado`.
- Un PDF cifrado sigue cifrado con su misma protección al final.
- `-j 1`, `--test-threads=2`, `fmt` y `clippy -D warnings` limpios.

## Review Focus

1. PDF cifrado o con contraseña de apertura: los pasos intermedios tienen que poder abrirse y el
   final conservar la protección.
2. Cancelar a mitad: no queda ningún archivo en la carpeta de salida.
3. Un paso falla (carácter que no se puede escribir, página que no existe tras quitar páginas): no
   se entrega nada y el error dice qué paso.
4. Avisos repetidos por varios pasos (firmado, etiquetas, PDF/A) salen una sola vez.
5. Páginas de los elementos tras reordenar: cada elemento va a la página nueva, no a la vieja.

---

### Tarea 1: `JobCtx::slice` (sp-core)

**Produce:** `pub fn slice(&self, from: f32, to: f32) -> JobCtx` — misma cancelación y plazo; su
progreso `f` se reporta como `from + f·(to − from)`.
Prueba: un hijo `slice(0.5, 1.0)` que reporta 0.5 llega al padre como 0.75; cancelar el padre
cancela el hijo.

### Tarea 2: `compose` (sp-docops)

**Archivos:** `crates/sp-docops/src/compose.rs` (nuevo), `op.rs`, `lib.rs`, `tests/compose.rs`.

**Produce:**
- `pub struct Compose { pages: Option<Vec<sp_organize::ItemSpec>>, steps: Vec<Step> }`
- `pub struct Step { op: DocOp (aplanado), images: Vec<u32> }` — `images` son índices en
  `Request::images`; el paso ve solo las suyas, en ese orden.
- `pub fn compose(qpdf, plan: &Compose, req: &Request, output: &OutputTarget, ctx) -> SpResult<JobOutcome>`
- Pasos admitidos: `Edit`, `Watermark`, `PageNumbers`, `Annotate`. Cualquier otro: `Unsupported`.
  Sin páginas y sin pasos: `Unsupported` («No hay nada que guardar.»).

Pruebas (PDF real, con PDFium): páginas + elemento caen donde toca; marca de agua + elemento en
una copia; cifrado conserva la protección; fallo en el segundo paso no deja salida; avisos sin
repetir; cancelación.

### Tarea 3: IPC

**Archivos:** `app/src-tauri/src/docops.rs` (+ donde se validen las entradas), `app/src/ipc/types.ts`.
`{ "op": "compose", "pages": […]?, "steps": [{ "op": "edit", …, "images": [0,1] }] }`. Entradas:
el PDF y hasta `MAX_IMAGES` imágenes, validadas como hoy.

### Tarea 4: páginas en el editor

Almacén: `layout: PageSlot[]` (`{ source: n }` | `{ blank: [w,h] }`), con historial. Panel de
miniaturas: **Añadir** (en blanco tras la actual), **Duplicar**, **Quitar**, mover arriba/abajo.
Los elementos van con su hueco (se guardan por id de hueco, no por número).

### Tarea 5: marca de agua y números en la cinta

Pestaña *Página*: Marca de agua y Números abren su panel a la derecha con los controles de sus
pantallas (extraídos a componentes compartidos). Lo pendiente se ve en la barra de estado.

### Tarea 6: cierre

Verificación de `AGENTS.md`, revisión independiente, resumen.
