# Editor, fase 8: editar el texto que ya trae el PDF — plan de implementación

> **Para quien lo ejecute:** superpowers:executing-plans, tarea a tarea, con TDD.

**Objetivo:** con «Editar texto» se elige un párrafo de la página, se reescribe y la copia lleva
el texto nuevo **en lugar** del viejo: el viejo desaparece del archivo (no queda tapado) y el
nuevo sigue siendo texto real, con la fuente, el cuerpo, el color y la alineación detectados.

**Arquitectura:** tres piezas.
1. `sp-pdf` (hilo actor de PDFium): `PdfService::remove_text` quita de una copia temporal los
   objetos de texto que caen en las cajas pedidas y guarda; `PdfDoc::page_blocks` da los párrafos
   editables (bloques de `sp-reflow`) con su estilo.
2. `sp-docops`: `DocOp::EditText { edits }` — abre (descifra a un temporal), quita el texto con
   PDFium, **comprueba** que fuera de las cajas la página se ve igual y que dentro no queda texto,
   escribe los párrafos nuevos partiendo líneas con las medidas reales de la fuente (las 14
   estándar, `winansi.rs`) y entrega como las demás (misma protección al final). Entra en `compose`.
3. Interfaz: herramienta «Editar texto» en *Inicio*; resalta los párrafos, clic para escribir
   dentro; lo pendiente va al almacén (`textEdits`) y sale en la misma copia.

**Spec:** `docs/superpowers/specs/2026-12-06-editor-unificado-design.md` §4.1 (enfoque A), §4.2,
§5.6 y §6 (fila 8). El usuario añadió (2026-12-06) la descripción de la edición directa: localizar
el texto en los objetos del PDF, leer posición, fuente y tamaño, cambiar el contenido, ajustar el
espacio y mantener la composición; con sus casos (nativo, escaneado, híbrido, protegido).

## Restricciones globales

- El original no se toca; los intermedios, en el `TempWorkspace`.
- Texto del documento fuera de logs, `Debug` y errores.
- PDFium solo en su hilo actor. Sin dependencias nuevas (MuPDF/PyMuPDF/Poppler siguen prohibidas).
- Si al quitar el texto cambia algo más de la página, **no hay copia** y se dice.
- El párrafo conserva su ancho; su alto crece o encoge. El resto de la página no se recoloca.
- Fuente: la estándar más parecida (sans/serif/mono, negrita, cursiva); se avisa de que la letra
  puede no ser idéntica a la original.
- Página sin texto real (escaneada): no hay párrafos editables; se dice y se ofrece «Tapar y reescribir».

## Decisiones

- **Granularidad:** el objeto de texto de PDFium (un `Tj`/`TJ`). Se quita el que tiene su centro
  dentro de la caja del párrafo. Si un objeto solo cae en parte (≥ 15 % de su caja fuera), el
  párrafo no se puede editar sin tocar lo de alrededor: error claro, sin copia.
- **Orden en `compose`:** páginas → `edit_text` → elementos → marca de agua → números → anotaciones
  → redacción.
- **Tope:** 200 párrafos por tarea; 20 000 caracteres por párrafo.

## Review Focus

1. Texto dentro de formularios XObject, girado o con CropBox/`/Rotate`: las cajas son las del visor.
2. PDF cifrado: se edita y la copia conserva su protección.
3. Párrafo que al crecer pisa lo de abajo: aviso (no se recoloca el resto).
4. Letras que la fuente estándar no tiene (fuera de WinAnsi): error que dice cuáles, sin copia.
5. Lo que PDFium no sabe volver a escribir (sombreados, imágenes en línea): la comparación de la
   página lo detecta y no hay copia.

---

### Tarea 0 (spike): quitar texto con PDFium y guardar
`crates/sp-pdf/src/edit.rs`: `PdfService::remove_text(input, output, zones: &[TextZone], check)
-> SpResult<Vec<usize>>` (cuántos objetos quitó por zona). Prueba con un PDF de dos líneas:
tras quitar la caja de la primera, el texto de la página es solo la segunda.

### Tarea 1: párrafos editables
`PdfDoc::page_blocks(index) -> SpResult<Vec<TextBlock>>` con
`TextBlock { at: Rect, text (líneas unidas por espacio; párrafos por \n), size, bold, italic,
serif/mono, color, align, line_height }`. Comando IPC `page_blocks(doc_id, page)`.

### Tarea 2: `DocOp::EditText`
`{ "op": "edit_text", "edits": [{ "page", "at", "text", "style": TextStyle, "line_height" }] }`.
Comprobación de la página (render antes/después fuera de las cajas) y de que no queda texto dentro.
Pruebas con PDF real: el texto viejo no está en la copia y el nuevo sí; el resto de la página y las
demás páginas no cambian; cifrado; carácter imposible; objeto a medias.

### Tarea 3: interfaz
Herramienta «Editar texto»; `textEdits` en el almacén (con historial); editor en línea sobre el
párrafo; paso `edit_text` en `composed`.

### Tarea 4: cierre
Verificación de `AGENTS.md`, revisión independiente, resumen.
