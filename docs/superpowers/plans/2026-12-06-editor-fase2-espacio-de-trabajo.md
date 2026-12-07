# Editor, fase 2: espacio de trabajo — plan de implementación

> **Para quien lo ejecute:** superpowers:executing-plans, tarea a tarea, con TDD.

**Objetivo:** que «Editar PDF» tenga el aspecto de la referencia del usuario: fila *Archivo* +
pestañas, cinta de grupos de iconos con rótulo, miniaturas a la izquierda, página grande al centro,
propiedades a la derecha; con deshacer/rehacer, portapapeles, orden y bloqueo de elementos.

**Arquitectura:** solo frontend. El almacén `editor/store.ts` gana historial, portapapeles, orden y
bloqueo. `PageEditor` gana un modo «a todo el hueco» con el zoom controlado desde fuera (las demás
pantallas lo siguen usando como hoy). `EditScreen` deja `DocScreen` y monta el espacio de trabajo
con piezas nuevas en `editor/workspace/`. La operación que se envía a Rust (`edit`) no cambia.

**Spec:** `docs/superpowers/specs/2026-12-06-editor-unificado-design.md` §5.2 y §6 (fila 2).

## Restricciones globales

- Solo tokens Seraphin (`app-*`, `brand-*`); iconos de `lucide-react`; vino solo para señalar.
- TypeScript estricto, sin `any`. React no procesa archivos.
- Teclado completo: pestañas como `tablist` (flechas), cinta como `toolbar`, menú Archivo como `menu`.
- Estados de carga, vacío, éxito y error.
- Sin dependencias nuevas. Sin cambios en Rust ni en el contrato IPC.
- Se conservan los nombres accesibles que ya usan las pruebas (herramientas, «Añadir al centro de
  la página», «Página siguiente», campos de «Elemento»).

## Fuera de esta fase (van en la suya)

- Añadir / Duplicar / Quitar / reordenar **páginas**: fase 6 (necesitan `Compose` en Rust para
  salir en la misma copia). El panel de miniaturas de esta fase solo navega.
- Grupo Fuente y escribir sobre la página: fase 3. Marcar: fase 4. Proteger y firmar: fases 5–7.
- Buscar texto: se deja para la fase 3 (no está en la fila 2 de §6).

## Review Focus

1. Deshacer tras arrastrar: un arrastre es un paso, no cien.
2. Atajos (Ctrl+Z/Y/C/X/V/D) dentro de un campo de texto o con texto de la página seleccionado: son del campo / de la selección.
3. Elemento bloqueado: ni ratón ni teclado lo mueven o borran; sí se puede elegir y desbloquear.
4. Cambiar de PDF o salir: historial y portapapeles no arrastran elementos al documento siguiente.
5. Documento de muchas páginas: las miniaturas no piden todas las imágenes a la vez.

---

### Tarea 1: almacén — historial, portapapeles, orden, bloqueo

**Archivos:** `app/src/features/editor/store.ts`, prueba nueva `store.test.ts`.

**Produce:**
- `PlacedItem.locked?: boolean`
- `undo(): void`, `redo(): void`, `canUndo`/`canRedo` derivables de `past.length`/`future.length`
- `copy(id)`, `cut(id)`, `clipboard: { element: EditorElement } | null`
- `duplicate(id, page, element)` no: pegar y duplicar son `add` desde la pantalla (que conoce la página)
- `toFront(id)`, `toBack(id)`, `setLocked(id, locked)`
- Cambios seguidos del mismo elemento en menos de 400 ms son un solo paso de historial.
- `clearItems`/`reset`/`confirmDiscard` vacían historial; `reset` también el portapapeles.

Pruebas: deshacer/rehacer de añadir, cambiar y borrar; rehacer se pierde al cambiar algo; fusión
de cambios seguidos y no fusión tras 400 ms; orden; bloqueo; `revision` sube al deshacer; vaciado.

### Tarea 2: `PageEditor` — modo a todo el hueco, zoom controlado, bloqueados

**Archivos:** `PageEditor.tsx`, `ElementLayer.tsx`, `PageEditor.test.tsx`.

**Produce:** props opcionales `zoom?: Zoom`, `onZoom?: (z: Zoom) => void`, `fill?: boolean`
(sin barra propia y ocupando el alto disponible) y `EditorItem.locked?: boolean`.

Pruebas: con `fill` no hay barra «Página y zoom»; el zoom que llega manda en el ancho; un elemento
bloqueado no se mueve con ratón ni flechas ni se borra con Supr, y su nombre dice «bloqueado».

### Tarea 3: piezas de la cinta

**Archivos nuevos:** `editor/workspace/Ribbon.tsx` (`RibbonTabs`, `RibbonGroup`, `RibbonButton`,
`FileMenu`), `editor/workspace/Thumbnails.tsx`, con sus pruebas.

- `RibbonTabs`: `tablist` con flechas; `RibbonGroup`: iconos + rótulo en versalitas, separador a la
  derecha; `RibbonButton`: icono con `aria-label`, `title`, `aria-pressed` opcional.
- `FileMenu`: botón «Archivo» (`aria-haspopup="menu"`), `menu` con flechas, Escape y clic fuera.
- `Thumbnails`: `nav` «Páginas»; un botón por página con su número, `aria-current="page"` en la
  actual, imagen con `loading="lazy"`.

### Tarea 4: `EditScreen` como espacio de trabajo

**Archivos:** `EditScreen.tsx`, `screens.test.tsx` (las de «Editar» y «cambios sin aplicar» se adaptan).

- Pestañas: *Inicio* (Páginas ‹ ›, Portapapeles, Organizar) · *Insertar* (herramientas) · *Vista*
  (miniaturas, propiedades). Fijos: Historial a la izquierda; Vista (zoom) y «Guardar copia» a la derecha.
- Archivo: Abrir otro PDF…, Guardar copia, Guardar copia en…, Cerrar PDF.
- Izquierda: miniaturas. Centro: página (`PageEditor fill`). Derecha: propiedades (lo que hoy es
  la tarjeta «Elemento», más la imagen elegida cuando la herramienta es Imagen).
- Barra de estado abajo: por qué no se puede guardar, progreso, resultado (Abrir / Mostrar en
  carpeta) o error.
- Sin PDF: estado vacío con «Elegir PDF» y los avisos de siempre.
- Atajos: Ctrl+Z, Ctrl+Y / Ctrl+Mayús+Z, Ctrl+C/X/V/D con un elemento elegido, Ctrl+S guardar copia.

### Tarea 5: cierre

Verificación de `AGENTS.md` (lo que el equipo permita), revisión independiente y resumen.
