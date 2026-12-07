# Editor de PDF unificado y texto seleccionable — diseño y plan de trabajo

Fecha: 2026-12-06 · Estado: **alcance confirmado por el usuario (2026-12-06, segunda ronda); pendiente de su visto bueno final**

## 1. Qué se pide y por qué

El editor actual es incompleto: es una columna de tarjetas con nueve botones, el texto del
documento no se puede seleccionar ni editar, y para marca de agua, firma o anotar hay que salir a
otra pantalla y generar una copia distinta cada vez. Se quiere un editor que se use como los de
escritorio conocidos: todo a mano en una cinta, texto del documento seleccionable y editable, y
una sola copia al final.

Peticiones del usuario (2026-12-06):

1. Cinta (ribbon), barra de herramientas, herramientas de formato y barra de comandos en el editor.
2. **General (visor, OCR y editor):** poder seleccionar el texto del documento abierto.
3. Editar directamente una línea de texto que ya existe (hoy solo se puede añadir un cuadro nuevo).
4. Marca de agua, firma, etc. dentro del editor, sin ir a su pantalla. Las pantallas sueltas se mantienen.
5. Destacar, subrayado, tachado y garabatear sobre el texto.
6. Firma desde una foto: quitar el fondo y dejar solo el trazo limpio, como si se hubiera dibujado.
7. Redactar (censura con barra negra) como herramienta del editor.

Añadido en la segunda ronda (2026-12-06):

8. Se trabajan **todos** los puntos.
9. Aspecto según la referencia del usuario (su «Editor de piezas»): miniaturas de las páginas a la
   izquierda con **Añadir, Duplicar y Quitar**, y arriba la barra con *Archivo*, pestañas y grupos
   de iconos con su rótulo debajo.
10. Redactar distingue tres cosas: **anotación de redacción** (superpuesta; el texto sigue ahí y
    se ve al pasar el cursor o al quitarla), **figura negra encima** (no modifica el contenido) y
    **redacción real** (permanente; el texto se elimina).
11. Editar texto **recoloca el párrafo**: cambiar una palabra corta por una larga no debe
    superponer nada; se comporta como un editor de texto normal.

## 2. Cómo está hoy (lo que se encontró)

- `app/src/features/editor/EditScreen.tsx`: tarjetas apiladas; herramientas Seleccionar, Texto,
  Imagen, Rectángulo, Elipse, Línea, Flecha, Dibujo, Tapar y reescribir. El texto se escribe en un
  cuadro aparte, no sobre la página. Sin deshacer/rehacer.
- Texto nuevo: solo Helvetica, tamaño y color (`sp-docops/elements.rs`). Sin negrita, cursiva,
  familia ni alineación.
- Visor (`viewer/PageList.tsx`) y editor (`PageEditor.tsx`) enseñan cada página como **imagen**:
  por eso no hay nada que seleccionar, aunque el PDF tenga texto (también tras el OCR).
- Rust ya sabe dónde está cada palabra (`page_text_rects`, lo usa Anotar) y, por carácter, su
  fuente, tamaño, negrita, cursiva y color (`sp-pdf/content.rs`). Al frontend solo llegan las cajas, sin el texto.
- Anotar ya tiene resaltar, subrayar y tachar, pero dibujando una zona, no seleccionando texto.
  **Garabatear (subrayado ondulado) no existe.**
- Editar, Firmar, Marca de agua, Anotar y Redactar son operaciones separadas (`DocOp`), cada una
  produce su copia.
- Redactar ya elimina de verdad (convierte en imagen las páginas afectadas); se marca con rectángulos.
- Firmar con imagen coloca la foto tal cual, con su fondo.

## 3. Objetivos, no-objetivos y anti-objetivos

**Objetivos:** los siete puntos de §1, sin romper las reglas del proyecto (todo local, el original
no se toca, React no procesa archivos, Rust valida todo lo que llega por IPC).

**No-objetivos (esta ronda):**
- Recolocar **la página entera** al editar. El párrafo editado sí se recoloca (sus líneas se
  vuelven a partir y su caja crece o encoge); lo que hay debajo no se mueve solo. Un PDF no tiene
  flujo de página: así trabajan también los editores de PDF de escritorio. Si el párrafo crece
  hasta pisar lo de abajo, se avisa y se ofrece reducir el cuerpo o mover el bloque.
- Editar como texto real lo que es una imagen escaneada sin OCR.
- Quitar las pantallas sueltas de Firmar, Marca de agua, Anotar o Redactar.
- Control de cambios, comentarios en hilo, comparación de documentos.

**Anti-objetivos (sería un fallo aunque funcione):**
- Que «editar texto» deje el texto antiguo escondido en el archivo sin avisar.
- Que redactar desde el editor sea menos seguro que la pantalla Redactar actual.
- Que el contenido del documento acabe en logs.
- Una cinta con botones que no hacen nada o que abren otra pantalla.

## 4. Enfoques considerados

### 4.1 Editar texto existente (el punto difícil)

| Enfoque | Qué hace | A favor | En contra |
|---|---|---|---|
| **A. Edición real con PDFium** (recomendado) | Quita de la página los objetos de texto del párrafo y lo vuelve a componer en su caja con el texto nuevo, con la fuente original si tiene las letras necesarias o una parecida si no | El texto viejo desaparece del archivo; la copia sigue siendo texto real | PDFium reescribe el documento: hay que comprobar que el resto se ve igual, y qué pasa con cifrado y firmas. Las fuentes incrustadas suelen traer solo las letras usadas |
| B. Cirugía del contenido con lopdf | Localiza y reescribe los operadores de texto a mano | Sin depender de cómo guarda PDFium | Mucho más trabajo y frágil (codificaciones, fuentes CID, formularios anidados) |
| C. Tapar y reescribir automático | Detecta la línea, la tapa con un rectángulo del color del fondo y escribe encima | Barato, ya casi existe | El texto viejo sigue en el archivo (se copia, se busca); falla con fondos que no son lisos |

**Propuesta:** A, empezando por una prueba corta (spike) sobre los PDFs de `docs/examples/` y el
corpus para medir en cuántos funciona. C queda como recurso por línea cuando A no pueda, **avisando**
de que ahí el texto antiguo sigue debajo. B se descarta salvo que el spike tumbe A.

### 4.2 Fuentes para texto nuevo y editado

- **Recomendado:** las 14 fuentes estándar de PDF (sans, serif y mono, cada una con negrita y
  cursiva), que no hay que incrustar ni añaden dependencias. Al editar una línea se elige la más
  parecida a la original (y la original misma si sirve).
- Alternativa posterior: incrustar fuentes libres de métrica compatible (Liberation, Carlito) para
  que el texto editado se parezca más. Aumenta el peso y hay que anotar licencias. Se decide con
  el resultado del spike.

### 4.3 Una sola copia desde el editor

- **Recomendado:** una operación compuesta (`DocOp::Compose { steps }`) que encadena en Rust las
  operaciones que ya existen (editar → firma → marca de agua → anotar → redactar) sobre temporales
  y entrega una sola copia. Reutiliza los motores y sus pruebas.
- Descartado: reimplementar cada cosa dentro de `Edit` (duplica código ya probado).

### 4.4 Texto seleccionable

- **Recomendado:** una capa de texto transparente encima de la imagen de la página, con las
  palabras en su posición; la selección y Ctrl+C son las nativas de la ventana. Un solo componente
  para visor y editor.
- Descartado: dibujar la selección a mano con el ratón (hay que rehacer teclado, accesibilidad y copiar).

## 5. Diseño

### 5.1 Texto seleccionable (visor, editor y resultado del OCR)

- Rust: comando nuevo que devuelve, por página, las líneas con sus palabras (texto y caja en
  coordenadas del visor). Se sirve desde el documento ya abierto. El texto no va a logs.
- Frontend: componente `TextLayer` sobre cada página montada en `PageList` y en `PageEditor`.
  Seleccionar arrastrando, doble clic para palabra, Ctrl+C, Ctrl+A por página, menú «Copiar».
- Página sin texto (escaneada): aviso discreto «Esta página es una imagen» con acceso a «PDF con OCR».
- En el editor, la selección abre una barra flotante: Copiar · Destacar · Subrayar · Tachar ·
  Garabatear · Redactar · Editar texto.

### 5.2 Espacio de trabajo del editor

```
┌──────────────────────────────────────────────────────────────────────────────────┐
│ [Archivo ▾]  Inicio   Insertar   Marcar   Proteger y firmar   Vista               │ pestañas
├──────────────────────────────────────────────────────────────────────────────────┤
│ ↶ ↷ │ + ⧉ 🗑 ‹ › │ ⎘ ✂ ⧉ │ Sans▾ 12▾ N K S ≡≡≡ ● │ ⬆⬇ 🔒 │ 🔍 │ − 100 % + ⛶        │ iconos
│ HISTORIAL  PÁGINAS  PORTAPAPELES   FUENTE         ORGANIZAR EDICIÓN   VISTA        │ rótulos
├─────────┬────────────────────────────────────────────────────────┬───────────────┤
│ ┌─────┐ │                                                        │ Propiedades   │
│ │  1  │ │                                                        │ (solo con algo│
│ └─────┘ │                                                        │  elegido o una│
│ ┌─────┐ │                        página                          │  herramienta  │
│ │  2  │ │                                                        │  con opciones)│
│ └─────┘ │                                                        │               │
│ [+ Añadir]                                                       │               │
│ [Duplicar][Quitar]                                               │               │
└─────────┴────────────────────────────────────────────────────────┴───────────────┘
```

- **Aspecto:** el de la referencia del usuario: fila de pestañas con *Archivo* a la izquierda;
  debajo, grupos de iconos separados por líneas con su rótulo en versalitas; panel de miniaturas a
  la izquierda con la página actual resaltada y su número; página grande en el centro.
- **Archivo:** abrir otro PDF, guardar copia, guardar copia en…, cerrar.
- **Grupos fijos (en todas las pestañas):** Historial (deshacer/rehacer, Ctrl+Z / Ctrl+Y) y Vista
  (zoom, ajustar, pantalla completa).
- **Pestañas:** *Inicio* (páginas, portapapeles, fuente, organizar, buscar) · *Insertar* (texto,
  imagen, formas, línea, flecha, dibujo, marca de agua, números de página) · *Marcar* (destacar,
  subrayado, tachado, garabatear, nota, borrador) · *Proteger y firmar* (redactar, firma) ·
  *Vista* (zoom, miniaturas, panel de propiedades).
- **Páginas (panel izquierdo y grupo Páginas):** Añadir (página en blanco del tamaño de la actual,
  después de ella), Duplicar, Quitar, anterior/siguiente y reordenar arrastrando. Son cambios
  pendientes como los demás (se deshacen) y se aplican al guardar la copia con el motor de
  Organizar que ya existe.
- **Portapapeles:** copiar, cortar, pegar y duplicar elementos colocados; copiar texto seleccionado.
- **Organizar:** traer al frente, enviar al fondo, bloquear un elemento.
- **Edición:** buscar texto en el documento (usa la capa de texto de §5.1).
- **Formato:** familia (sans/serif/mono), tamaño, negrita, cursiva, subrayado, color, alineación.
  Actúa sobre el texto elegido. Rust: `Element::Text` gana esos campos (con valores por defecto,
  para no romper el contrato actual).
- **Escribir sobre la página:** doble clic en un texto lo edita en su sitio; el cuadro lateral queda
  como panel de propiedades.
- **Deshacer/rehacer** en el almacén del editor (historial de estados).
- La pantalla usa todo el ancho y alto de la ventana (hoy la página está limitada al 70 % del alto).
- Todo con tokens Seraphin, teclado completo (la cinta como `tablist` + `toolbar` con flechas) y
  estados de carga, vacío, éxito y error.

### 5.3 Marcado de texto

- Rust: `Mark::Squiggly` (anotación `/Squiggly` con su apariencia ondulada), listado y borrador incluidos.
- Los cuatro marcados se aplican a la selección de texto (cajas exactas por línea) o, como hoy,
  dibujando una zona.

### 5.4 Marca de agua, firma y demás dentro del editor

- La cinta abre cada herramienta en el panel lateral con los mismos controles de su pantalla (se
  extraen a componentes compartidos; las pantallas sueltas los siguen usando).
- Lo pendiente se ve sobre la página antes de guardar. «Guardar copia» envía una sola tarea
  `Compose`. Orden fijo: texto editado → elementos y firma → marca de agua → anotaciones → redactar.
- Con zonas de redacción pendientes se avisa, como hoy, de que esas páginas pasan a ser imagen.

### 5.5 Redactar desde el editor (tres niveles, con su nombre en pantalla)

| Nivel | Qué es | Qué pasa con el texto |
|---|---|---|
| **Tapar** (figura negra) | Un rectángulo negro encima; ya existe como forma con relleno | Sigue en el archivo: se puede copiar y buscar. Se dice en pantalla |
| **Marca de redacción** | Anotación PDF estándar (`/Redact`) ajustada al texto elegido o a una zona. Al pasar el cursor deja ver lo que tapa; se puede quitar. Se puede guardar la copia con las marcas aún sin aplicar, para revisarlas otro día o que las revise otra persona | Sigue en el archivo hasta que se aplique. Se avisa al guardar |
| **Aplicar redacción** (real) | Convierte las marcas en eliminación permanente con el motor actual de Redactar | Eliminado; no se recupera. Esas páginas pasan a ser imagen, como hoy |

- Marcar: seleccionando texto (barras ajustadas a cada línea, como en la captura) o dibujando una zona.
- Rust: `Mark::Redact` en Anotar (crear, listar y quitar), y Redactar acepta como zonas las
  marcas `/Redact` que ya traiga el PDF.
- «Aplicar redacción» pide confirmación diciendo cuántas marcas y en qué páginas.

### 5.6 Editar texto existente (por párrafos, recolocando)

- Con «Editar texto», al pasar por la página se resaltan los **párrafos** editables (los detecta
  `sp-reflow`, que ya agrupa líneas en bloques con su alineación para PDF → Word). Clic para
  escribir dentro, como en un editor de texto: el cursor va por el párrafo y las líneas se parten
  solas al ancho del bloque.
- Al escribir, la interfaz enseña el párrafo recompuesto en vivo (tapa el original en pantalla);
  la composición definitiva (partir líneas, alineación izquierda/centro/derecha/justificada,
  interlineado) la hace Rust con las medidas reales de la fuente, y la interfaz usa esas mismas
  medidas para que lo que se ve sea lo que se guarda.
- Rust (crate puro, en el hilo actor de PDFium): quita los objetos de texto del párrafo, escribe
  el nuevo con la fuente, el tamaño, el color y la alineación detectados, y **compara el resto de
  la página** con el original; si algo más cambió, no hay copia y se dice.
- La caja del párrafo conserva su ancho; su alto crece o encoge. Si crece hasta pisar otro
  contenido: aviso con dos salidas (reducir el cuerpo para que quepa, o mover/redimensionar el bloque).
- Formato dentro del párrafo: la barra de Fuente actúa sobre todo el bloque (familia, tamaño,
  negrita, cursiva, color, alineación). Mezclar estilos dentro de un mismo párrafo se conserva si
  ya venía así en lo que no se toca; aplicar estilo a una palabra suelta queda para después.
- Si la fuente original no tiene las letras nuevas, se usa la más parecida y se avisa.
- Página escaneada (aunque tenga OCR): el texto visible son píxeles; ahí solo cabe tapar y
  reescribir, y se dice así.
- Texto girado, en tablas apretadas o en columnas: se edita el bloque detectado; si la detección
  no es fiable (bloques que se solapan), se ofrece editar línea a línea.
- PDF firmado digitalmente: aviso de que la firma deja de valer (como en las demás herramientas).

### 5.7 Firma desde una foto

- Rust (con el crate `image`, ya en el árbol; sin dependencias nuevas): pasa a grises, estima el
  fondo por zonas (aguanta papel no blanco, sombras y renglones tenues), deja la tinta como
  opacidad sobre fondo transparente, limpia motas, suaviza el borde y recorta a lo que ocupa el trazo.
- Interfaz: al elegir «Imagen» aparece «Limpiar el fondo» (activado), un control de sensibilidad,
  tinta original/negra/azul y la vista previa sobre papel con una línea de firma, para ver que no la tapa.
- El resultado es un PNG transparente que sigue el camino actual de la firma dibujada.
  Decisión mía: no se convierte en trazos vectoriales; el resultado visible es el mismo y es más fiable.

## 6. Plan de trabajo (fases, en orden)

Cada fase se cierra con la verificación completa de `AGENTS.md` y deja la app utilizable.

| # | Fase | Entrega | Tamaño |
|---|---|---|---|
| 0 | Spike de edición real de texto | Informe corto: en qué PDFs se puede quitar y recomponer un párrafo con PDFium, fuentes, cifrado. Código desechable | Pequeño |
| 1 | Texto seleccionable | Seleccionar y copiar en visor y editor (también tras OCR) | Mediano |
| 2 | Espacio de trabajo | Aspecto de la referencia: pestañas, grupos de iconos, miniaturas a la izquierda, propiedades a la derecha, pantalla completa, deshacer/rehacer, portapapeles y orden de elementos | Grande |
| 3 | Formato y escribir sobre la página | Fuente (familia, tamaño, negrita, cursiva, subrayado, color, alineación) en Rust y en la cinta; texto editable en su sitio | Mediano |
| 4 | Marcado | Garabatear + los cuatro marcados sobre selección de texto, dentro del editor | Mediano |
| 5 | Firma desde foto | Limpieza del fondo en Firmar y en el editor | Pequeño-mediano |
| 6 | Todo en una copia | `Compose`; páginas (añadir, duplicar, quitar, reordenar), marca de agua, firma, números y anotaciones desde la cinta | Grande |
| 7 | Redactar en el editor | Los tres niveles: tapar, marca de redacción (`/Redact`) y aplicar | Mediano |
| 8 | Editar texto existente | Edición real por párrafos con recolocación; recurso a tapar y reescribir | Muy grande (según fase 0) |

Tras aprobar este documento, cada fase tendrá su plan detallado en `docs/superpowers/plans/`
(tareas, archivos, contratos y pruebas), como las fases 1–9.

## 7. Riesgos

- **Fase 8:** depende de cómo PDFium guarde el documento. Por eso va el spike primero; si falla,
  se replantea antes de invertir en ella. Recomponer párrafos añade otro riesgo: que el texto
  nuevo no mida igual que el original (otra fuente) y las líneas no partan donde partían.
- **Páginas en el editor:** quitar o reordenar páginas cambia a qué página pertenece cada elemento
  pendiente; el almacén debe seguir a la página, no a su número.
- **Capa de texto:** en PDFs con texto girado o con fuentes sin mapa Unicode la selección puede
  no coincidir con lo que se ve; se prueba con el corpus.
- **Fase 2** toca la pantalla más usada del editor: las pruebas actuales de `EditScreen` se reescriben.
- **`Compose`:** un fallo a mitad no puede dejar copia parcial (ya es regla del proyecto).

## 8. Decisiones del usuario (2026-12-06)

1. **Redactar:** los tres niveles de §5.5, cada uno con su nombre y su aviso.
2. **Barra superior:** como su referencia visual (§5.2).
3. **Editar texto:** recoloca el párrafo (§5.6). Límite aceptado por diseño y pendiente de que el
   usuario lo confirme: no se recoloca el resto de la página.
4. Se trabajan todos los puntos, en el orden de §6.
5. **Redactar conserva el texto** (2026-12-06, tras ver la fase 7): al aplicar la redacción, lo
   normal es que lo que no se redacta siga siendo texto; la copia solo de imágenes pasa a ser una
   casilla del diálogo («más seguro»). Hoy las páginas que llevan algo redactado siguen pasando a
   imagen; que conserven también su texto fuera de las zonas queda pendiente y se apoyará en el
   mismo motor que la fase 8 (quitar objetos de texto de la página).
6. **Editar texto es edición directa** (2026-12-06): se localiza el texto en los objetos del PDF,
   se leen su posición, fuente y tamaño, se cambia el contenido y se ajusta al espacio del
   párrafo manteniendo la composición; el texto viejo no queda en la copia. Es el enfoque A de §4.1.
