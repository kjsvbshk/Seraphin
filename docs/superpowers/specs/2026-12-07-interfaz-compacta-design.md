# Interfaz compacta: inicio, espacios de trabajo, visor con herramientas y tour guiado

Estado: **aprobado e implementado** (2026-12-07), en una sola versión: **v1.2.0** (decisión del usuario).
Base: el espacio de trabajo de «Editar PDF» (`2026-12-06-editor-unificado-design.md` §5.2), ya en la v1.1.0.

## 1. Qué se pide y por qué

Petición del usuario (2026-12-07):

1. **Inicio**: las herramientas de cada categoría (Convertir, Organizar, Editar…), más grandes y
   con un icono a la izquierda que corresponda a lo que hacen.
2. **Herramientas con vista del archivo**: misma distribución que el editor (cinta arriba,
   páginas a la izquierda, documento al centro, opciones a la derecha, estado abajo). Las
   opciones cambian con la herramienta; la distribución y el sitio de cada cosa, no.
3. **Abrir archivo**: además de ver el PDF, un panel con lo que la aplicación puede hacer con él.
4. **Tour guiado**: uno general y uno por herramienta, que enfoque cada zona con transiciones
   suaves y un texto que explique qué hace.

Por qué: todo a mano, «como un editor profesional», sin bajar con la rueda para encontrar opciones.

## 2. Cómo está hoy

- `features/home/Home.tsx`: zona de soltar grande con un párrafo largo y cinco tarjetas de
  categoría; cada herramienta es un botón de texto de 13 rem. Hay 32 herramientas (`tools.ts`).
- Pantallas de herramienta: columna centrada de 48 rem con scroll (`ScreenLayout` → `DocScreen`):
  archivo, opciones, vista de la página, salida y botón, uno debajo de otro.
  - Con vista de página (`PageEditor`): Anotar, Recortar, Redactar, Firmar, Firmar con
    certificado; Rellenar formularios enseña sus campos.
  - Con miniaturas (`PageGrid`): Organizar, Extraer, Borrar, Rotar.
  - Sin vista: Marca de agua, Numerar, Proteger, Desbloquear, Aplanar, Comprimir, PDF/A, Unir,
    Dividir y las conversiones.
- `features/viewer/Viewer.tsx`: pestañas, barra de zoom y página, y el documento. Nada más.
- Solo «Editar PDF» usa el espacio de trabajo (`editor/workspace/`: `Ribbon`, `Thumbnails`,
  paneles), montado a mano dentro de `EditScreen.tsx` (1 291 líneas).
- No hay tour ni ayuda en pantalla.

## 3. Metas, fuera de alcance y lo que sería un fracaso

**Metas**
- En una ventana de 1280 × 720, ninguna herramienta obliga a hacer scroll para llegar a una
  opción o al botón principal (el documento sí se desplaza, como en cualquier editor).
- La misma cosa está en el mismo sitio en todas las herramientas.
- Desde un PDF abierto se llega a cualquier herramienta con ese archivo ya cargado.
- Quien abre la app por primera vez entiende qué hay y dónde, sin leer documentación.

**Fuera de alcance**
- Funciones nuevas de PDF y cambios en Rust o en el contrato IPC (salvo que una vista previa lo
  exija; hoy no se prevé ninguno).
- Fundir todas las herramientas en el editor único (ver enfoque B).
- macOS.

**Sería un fracaso**
- Que una herramienta pierda una opción o cambie lo que escribe en la copia.
- Que el tour estorbe: que no se pueda saltar, que reaparezca solo, o que tape lo que explica.
- Más del ~10 % de superficie en vino, o colores fuera de los tokens Seraphin.

## 4. Enfoques

**A. Un armazón común y cada herramienta lo rellena (recomendado).** Se extrae de `EditScreen` un
componente `Workspace` (cinta, panel izquierdo, centro, panel derecho, barra de estado) y cada
herramienta declara sus pestañas, grupos y paneles. Las operaciones que se envían a Rust no
cambian. Coste: migrar pantalla a pantalla y adaptar sus pruebas. Riesgo bajo: cada migración es
independiente y se puede publicar por tandas.

**B. Un solo editor con todas las herramientas como modos.** Máxima coherencia, pero obliga a
reescribir el almacén y la composición de la copia para operaciones que hoy no se encadenan
(cifrar, comprimir, PDF/A, firmar con certificado). Riesgo alto para la integridad del documento.
No se propone.

**C. Reestilar cada pantalla por separado.** Más rápido al principio, pero la distribución
volvería a divergir y el tour tendría que conocer cada pantalla. Descartado.

## 5. Diseño propuesto (enfoque A)

### 5.1 Inicio

- La zona de soltar pasa a ser una franja baja: título corto, una línea de apoyo y los tres
  botones (Abrir PDF, Imágenes a PDF, Convertir a PDF). El párrafo largo desaparece: lo que
  explicaba lo dicen ahora las propias tarjetas y el tour.
- Cada herramienta es una tarjeta de unos 56 px de alto: a la izquierda, un cuadro con su icono
  (`lucide-react`, 18 px); a la derecha, el nombre en negrita y una línea que dice qué hace
  («Une varios PDF en uno»). Las no disponibles conservan «Pronto».
- `ToolDef` gana `icono` y `descripcion`.
- Distribución (decisión pendiente, §8.1): categorías en una lista a la izquierda y, a la
  derecha, las tarjetas de la categoría elegida, con «Todas» y un buscador.

### 5.2 Armazón `Workspace`

```
┌ Archivo │ Pestañas de la herramienta ───────────────── Guía ┐
│ Cinta: grupos de iconos con rótulo          Vista │ Acción  │
├──────────┬────────────────────────────────┬────────────────┤
│ Páginas  │                                │ Opciones de la │
│ (minia-  │          Documento             │ herramienta    │
│ turas)   │                                │                │
├──────────┴────────────────────────────────┴────────────────┤
│ Estado: qué falta, progreso, resultado (Abrir / Carpeta)   │
└────────────────────────────────────────────────────────────┘
```

- Fijo en todas: menú **Archivo** (abrir otro, guardar copia, guardar en…, cerrar), zoom y
  navegación de páginas, **acción principal** arriba a la derecha, barra de estado abajo,
  miniaturas a la izquierda y opciones a la derecha (los dos paneles se pueden plegar).
- Variable: las pestañas y grupos de la cinta y el contenido del panel derecho.
- Sin archivo: estado vacío con «Elegir PDF» y los avisos de la herramienta.
- `EditScreen` pasa a usar el armazón sin cambiar su comportamiento (sus pruebas son la red).

### 5.3 Qué va en cada herramienta

| Grupo | Herramientas | Centro | Panel derecho |
|---|---|---|---|
| Sobre la página | Anotar, Redactar, Recortar, Firmar, Firmar con certificado, Rellenar formularios | página editable (como hoy) | propiedades de lo elegido |
| Con vista previa nueva | Marca de agua, Numerar páginas | página con el resultado superpuesto (ya existe en el editor) | sus ajustes |
| De páginas | Organizar, Extraer, Borrar, Rotar | rejilla de páginas (como hoy) | rangos y ajustes |
| De documento | Proteger, Desbloquear, Aplanar, Comprimir, PDF/A, PDF con OCR, PDF a Word/Excel/PowerPoint, PDF a imágenes | página en solo lectura | sus ajustes |
| De varios archivos | Unir, Dividir, Imágenes a PDF, Convertir a PDF | lista de archivos; vista del elegido si es PDF o imagen | sus ajustes |

Las herramientas de documento y de varios archivos son decisión pendiente (§8.2).

### 5.4 Visor con herramientas

- El visor usa el mismo armazón: pestañas de archivos, miniaturas a la izquierda y, a la
  derecha, el panel **«Qué quieres hacer»**: las herramientas por categoría, con su icono, y un
  buscador. Elegir una abre esa herramienta con el PDF de la pestaña ya cargado.
- La contraseña de apertura ya tecleada viaja en memoria a la herramienta (nunca a disco ni a
  logs), para no pedirla dos veces.
- Las herramientas que no aceptan PDF no aparecen; las que no están disponibles salen apagadas
  con su motivo.

### 5.5 Tour guiado

- Componente propio, sin dependencias nuevas: oscurece la pantalla, deja un hueco sobre la zona
  que explica y pone al lado un cuadro con título, texto, «paso 2 de 6», Anterior, Siguiente y
  Saltar. El hueco se desliza de una zona a otra (unos 250 ms); con «reducir movimiento» del
  sistema, cambia sin animación.
- Los pasos se declaran por pantalla y apuntan a marcas `data-tour` del armazón, así que una
  herramienta nueva solo aporta sus textos.
- **General**: inicio (soltar archivos, categorías, tareas, ajustes) y el armazón (cinta,
  páginas, documento, opciones, estado, guardar copia).
- **Por herramienta**: 3 a 6 pasos con lo propio de cada una.
- Cuándo sale (decisión pendiente, §8.3): el general, solo la primera vez; el de cada
  herramienta se ofrece con un aviso discreto la primera vez y siempre desde el botón **Guía**.
- Lo visto se recuerda en `localStorage`. Nada sale del equipo.
- Accesible: el cuadro es un diálogo con el foco dentro, Esc lo cierra, flechas para moverse, y
  el texto se anuncia a lectores de pantalla.

## 6. Tandas de trabajo

El usuario aprobó el plan y pidió hacerlo entero como un solo cambio, publicado como **v1.2.0**
(no una versión por tanda). Orden seguido: inicio → armazón → herramientas → visor → guía.

## 7. Restricciones

- Solo tokens Seraphin y `lucide-react`; TypeScript estricto; teclado y lectores de pantalla en
  todo lo nuevo.
- Se conservan los nombres accesibles que usan las pruebas, salvo donde el cambio sea el objetivo.
- React sigue sin procesar archivos; ninguna operación de Rust cambia.
- Sin dependencias nuevas. Sin red.

## 8. Decisiones

Al aprobar el plan, el usuario dio por buenas las tres propuestas:

1. **Inicio**: categorías a la izquierda y tarjetas de la elegida a la derecha, con «Todas» y buscador.
2. **Herramientas sin vista**: también usan el armazón, con el documento en solo lectura (las
   conversiones abren el PDF solo para enseñarlo y lo cierran al salir).
3. **Guía**: la general sale sola la primera vez (solo si se arranca en Inicio); la de cada
   herramienta se ofrece con un aviso, y todas están siempre en el botón «Guía».

## 8 bis. Cómo quedó (ajustes sobre lo previsto, decididos al probarlo)

- La barra de arriba lleva el título, **el archivo** (nombre, páginas, Elegir PDF, Quitar), el
  zoom y la página, y la acción principal. Lo propio de la herramienta (p. ej. las herramientas de
  Anotar) va en una **segunda fila**, solo si la herramienta la usa.
- **Dónde se guarda** va a la derecha de la barra de estado; a la izquierda, qué falta y el resultado.
  Así el panel derecho queda para las opciones.
- Los avisos y explicaciones que no se eligen (`PanelNotes`) van al final del panel, tras las opciones.
- El visor tiene su propia guía («Documentos»).
- La contraseña ya escrita en el visor viaja en memoria a la herramienta (un solo uso), nunca a disco.
- «Editar PDF» conserva su espacio de trabajo; solo se le añadieron las marcas de la guía.
- Medido a 1240 × 705: el panel de opciones cabe sin desplazarse en todas las herramientas salvo
  Firmar con certificado, Redactar, Anotar, Firmar y PDF/A, donde lo que queda abajo son
  explicaciones o la lista de lo ya colocado.

## 9. Riesgos

- `EditScreen.tsx` no se migró al armazón común (ya tenía la misma distribución): menos riesgo.
- Muchas pruebas de pantalla dependen de la estructura actual; habrá que adaptarlas tanda a tanda.
- Ventanas pequeñas: por debajo de unos 1100 px de ancho los paneles laterales se pliegan solos.
- El tour depende de que las marcas `data-tour` existan: una prueba recorrerá cada tour
  comprobando que todos sus pasos encuentran su zona.
