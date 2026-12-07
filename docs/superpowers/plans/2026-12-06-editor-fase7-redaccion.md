# Editor, fase 7: redactar en tres niveles — plan de implementación

> **Para quien lo ejecute:** superpowers:executing-plans, tarea a tarea, con TDD.

**Objetivo:** que desde la cinta del editor (pestaña *Proteger*) se pueda tapar con una figura,
marcar para redactar y aplicar la redacción, diciendo en pantalla qué hace cada cosa.

**Arquitectura:** la marca es una anotación `/Redact` (`Mark::Redact` en `sp-docops/annotate.rs`).
Aplicar es una operación propia, `DocOp::ApplyRedactions { areas, keep_text }`, que junta las
marcas `/Redact` del PDF con las zonas que se piden ahora y delega en `DocOp::Redact`. En
`compose` solo puede ser el último paso. El frontend la envía al final de la cadena.

**Spec:** `docs/superpowers/specs/2026-12-06-editor-unificado-design.md` §5.5 y §6 (fila 7).

## Restricciones globales

- Lo que queda bajo una zona aplicada no está en la copia; el original no se toca.
- Nada de lo tapado en errores, `Debug` ni logs.
- **Por defecto se conserva el texto** de lo que no se redacta (`keep_text: true`; decisión del
  usuario, 2026-12-06). La copia solo de imágenes es una casilla del diálogo.
- Una marca sin aplicar se avisa siempre («todavía no eliminan nada»).
- Sin dependencias nuevas.

## Decisiones

- Operación aparte (`apply_redactions`) y no una opción de `redact`: `redact` sigue exigiendo zonas.
- La marca no lleva apariencia `/RO`; dejar ver lo tapado al pasar el cursor es solo de la interfaz.
- Las marcas puestas en esta sesión viajan como zonas (`areas`), no se escriben antes como anotación.

## Review Focus

1. Marcas `/Redact` ocultas, sin `/QuadPoints` o con `/QuadPoints` mal formados: nunca se aplica
   de menos (ante la duda entra también el `/Rect`).
2. Páginas giradas o con CropBox: la zona aplicada es la que se ve.
3. Páginas reordenadas en la misma copia: cada zona va a su página nueva.
4. Atajos de teclado con el diálogo de confirmación abierto: nada se guarda ni cambia por debajo.
5. Zonas de menos de un punto (un signo suelto): no tumban la redacción.

---

### Tarea 1: la marca (`sp-docops`)
`Mark::Redact { rects }`; se lista como `"redact"` y se puede quitar; aviso `UNAPPLIED`.
Pruebas: `tests/annotate.rs` (`a_redaction_mark_says_it_removes_nothing_yet_and_can_be_listed_and_removed`).

### Tarea 2: aplicar (`sp-docops`)
`DocOp::ApplyRedactions`; `annotate::redact_zones`; `compose::check` (solo al final).
Pruebas: `tests/redact.rs` (`applying_the_redaction_removes_what_the_marks_of_the_pdf_cover`,
`zones_given_now_are_applied_with_the_marks`, `a_hairline_zone_does_not_stop_the_redaction`),
`tests/compose.rs` (`the_redaction_is_applied_at_the_end_over_everything_else`), unitarias de
`compose` y de `zone_rects`.

### Tarea 3: IPC y tipos
`AnnotationMark` `redact`, `ExistingAnnotation.kind` `redact`, `DocOperation` `apply_redactions`,
`ComposeStep`.

### Tarea 4: interfaz
Pestaña *Proteger* › grupo *Redactar*: «Tapar con una figura», «Marcar para redactar», «Marcar una
zona», «Quitar marcas de redacción de la página», «Aplicar redacción» (diálogo
`workspace/ApplyRedaction.tsx`). Franja que explica los tres niveles.
Pruebas: `screens.test.tsx`, «Editar: redactar en tres niveles».

### Tarea 5: cierre
Verificación de `AGENTS.md`, revisión independiente, resumen.
