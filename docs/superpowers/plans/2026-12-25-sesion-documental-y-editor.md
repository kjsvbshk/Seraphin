# Seraphin PDF · Un documento, varias herramientas, una entrega

Plan de implementación del 25 de diciembre de 2026. Estado propuesto, sin cambios de código. Complementa el [diseño base](../specs/2026-11-27-seraphin-pdf-design.md), el [editor unificado](../specs/2026-12-06-editor-unificado-design.md) y el [plan de composición](2026-12-06-editor-fase6-una-sola-copia.md). La petición actual amplía el alcance de la copia única a toda la aplicación. Las decisiones nuevas de este documento se distinguen de las capacidades existentes.

## Resultado que debe poder comprobar una persona

Abre un contrato una vez. Quita la página 2, añade una foto al final, corrige texto, reconoce el escaneo, numera, comprime y coloca una firma visual. Vuelve a Organizar y deshace el último cambio. En todo momento ve la revisión actual. Puede salir de una herramienta sin perder el trabajo. Solo cuando pulsa **Finalizar** elige dónde guardar. Obtiene un PDF verificable y conserva los originales intactos. Puede seguir trabajando sin reabrir el resultado.

El usuario elige la siguiente herramienta sobre la marcha. No hay constructor de secuencias, recetas obligatorias ni lista previa de pasos. Los perfiles guardan únicamente opciones de una herramienta. «Aplicar» actualiza la sesión local. «Finalizar» crea la salida elegida. El disco puede contener temporales privados durante la sesión, nunca copias intermedias en la carpeta del usuario.

**Prioridad de entrega**. Primero proteger el documento y conservar la continuidad. Después reducir esfuerzo y mejorar legibilidad. Por último ampliar funciones. Cada bloque deja una versión instalable. Ejecutar en orden, sin revisiones intermedias del propietario. Si una comprobación falla, corregirla y repetirla antes de habilitar lo afectado. Mantener los demás avances verificables. Entregar al final una única relación de resultados, fallos y limitaciones.

## Base comprobada y límites

- `app/src/features/editor/EditScreen.tsx` contiene un componente interno `Workspace`, campos, texto en línea, portapapeles, atajos y construcción de operaciones. Ya existen `PageEditor`, `ElementLayer`, `editor/workspace/`, `store.ts` y `operation.ts`. Extraer sobre ellos.
- `app/src/features/workspace/Workspace.tsx` ya distribuye centro, cinta, estado y acciones mediante portales. Su `WorkspaceDoc.docId` identifica la vista abierta en Rust. Una sesión tiene vida más larga que la vista y puede cambiar de revisión.
- `crates/sp-docops/src/compose.rs` ya aplica páginas y pasos en orden, usa temporales y limita cada composición a 16 pasos. Mantener el límite por petición. Una sesión puede superar 16 acciones mediante revisiones independientes. No alterar el orden de acciones entre herramientas para ahorrar trabajo.
- `sp-core` ya aporta `TempWorkspace`, control de trabajos, cancelación y creación exclusiva de salidas. Extender su ciclo de vida con cuidado. El cierre normal de un temporal no cubre una caída abrupta.
- `home/route.ts` agrupa por extensión y `home/drop.ts` puede navegar varias veces. `home/toolInfo.ts` ya normaliza acentos. `convert/SettingsScreen.tsx` ya advierte sobre vínculos de Office. Conservar esos aciertos.
- Se mantienen Windows x64, uso local, recursos empaquetados, licencias, CSP y límites de AGENTS.md. No añadir servicios, telemetría ni dependencias por defecto. Las rutas indicadas bajo `features/` son relativas a `app/src/`. Los nombres nuevos son propuestas.

## Fase 0 · Medir y asegurar el comportamiento existente

- [ ] Inventariar cada entrada de `home/tools.ts` y sus rutas en `App.tsx`, comandos, motores, validaciones, límites y pruebas. Registrar por herramienta si lee, transforma, combina, divide o exporta. Marcar lo ya resuelto antes de crear módulos. Revisar las deudas de pruebas manuales del índice.
- [ ] Preparar documentos sintéticos con texto, escaneo, rotación, páginas repetidas, formularios, marcadores, firmas de prueba, contraseña, adjuntos, enlaces externos, PDF/A y un archivo dañado. Incluir nombres Unicode y carpetas sin escritura. No tocar `docs/examples/`. Registrar huellas de originales y listados de destino antes y después.
- [ ] Medir la versión base instalada en Windows. Registrar equipo, RAM, escala, versión WebView2, tiempos p50/p95, memoria máxima y disco temporal. Repetir al final con los mismos archivos. Separar arranque frío y caliente. Mantener todos los registros locales y sin nombres reales.
- [ ] Capturar inicio, editor, organización, conversión, ajustes, progreso y error en ambos temas con datos sintéticos. Añadir pruebas de comportamiento antes de extraer código. Comparar representación y contenido, evitando exigir igualdad binaria de PDFs con fechas o identificadores variables.

**Salida**. Matriz de cobertura, pruebas reproducibles y fallos previos separados de las regresiones. No usar la puntuación de la revisión como medición de rendimiento.

## Fase 1 · Privacidad por defecto

- [ ] Revisar selección automática en `sp-convert`, `sp-office`, capacidades, preferencias, reintentos y comprobaciones de licencia al arrancar. Proponer modo estricto predeterminado para instalaciones nuevas y migración segura de preferencias antiguas. En estricto excluir automatización y sondeos de Microsoft Office, incluido «Reintentar con Word». Si falta el motor local, dar alternativa local o explicar la indisponibilidad. Nunca cambiar de política en silencio.
- [ ] Conservar compatibilidad con Office únicamente mediante elección explícita informada. Antes de activarla explicar que Office puede descargar recursos vinculados. Mostrar motor y política efectiva en Ajustes y antes de trabajos afectados. Revalidar en Rust al encolar y ejecutar, también para sesiones y lotes. Si se endurece la política con trabajos activos, ofrecer cancelarlos y no anunciar el nuevo estado hasta resolverlos.
- [ ] Auditar recursos externos en HTML, EPUB, ZIP, documentos vinculados, fuentes, previsualizaciones y procesos hijos. Probar con receptores locales controlados y observación de conexiones por proceso, incluidas consultas DNS. Verificar sin red y con red disponible en entorno aislado. No afirmar «cero conexiones» basándose solo en la CSP o en usar LibreOffice. Si un motor intenta salir, excluir esa ruta de estricto hasta corregirla.
- [ ] Revisar `app/src-tauri/src/{commands,protocol,closing,print_to_pdf}.rs`, capabilities y logs. Validar rutas y recursos en Rust, rechazar temporales ajenos, no exponer permisos generales. Acotar vida de contraseñas y claves al trabajo que las necesita, limpiar campos al terminar, cancelar o fallar. Excluirlas de historial, eventos, trazas, volcados de diagnóstico y recuperación. Documentar los límites de borrado de copias en memoria.
- [ ] Actualizar README, inicio, indicador de privacidad, ajustes, ayudas y errores con la misma promesa verificable. Explicar temporales y que una carpeta de destino sincronizada depende del sistema del usuario.

**Salida**. Probar instalación nueva, actualización, preferencias dañadas, Office presente o ausente, reintentos y cambio de política. Cero solicitudes externas observadas en las rutas habilitadas en estricto. Conservar evidencia de motores y casos cubiertos, sin extrapolar a rutas no probadas.

## Fase 2 · Separar el editor sin cambiar el resultado

Trabajar primero en `features/editor/`. Un cambio pequeño por fila, pruebas antes y después. Mantener temporalmente los mismos contratos públicos. No mezclar rediseño, cambios de geometría y extracción de componentes.

| Orden | Extraer desde EditScreen | Destino propuesto y responsabilidad | Prueba de equivalencia |
|---|---|---|---|
| 2.1 | TOOL_GROUPS, TABS, MARKS, ALIGNS, etiquetas | `tools/catalog.ts` y `tools/labels.ts` con descriptores y disponibilidad | Orden, botones, ayudas, herramientas desactivadas |
| 2.2 | elementName, addElement, toEditorItem, shiftedInto, addCopy | `elements/factory.ts` y `elements/clipboard.ts`, funciones puras sobre modelos existentes | Pegado desplazado, límites de página, rotación, imágenes compartidas |
| 2.3 | ElementFields, InlineText y ayudas de texto | `properties/ElementFields.tsx`, `text/InlineText.tsx`, reutilizar fields y TextBlocks | Acentos, IME, Escape, Enter, foco y deshacer como una edición |
| 2.4 | inField, ribbonKey, escuchas y acciones de página | `hooks/useEditorShortcuts.ts`, `workspace/PageAction.tsx` y PagePanels | Escribir sin disparar atajos, teclado en cinta, sin escuchas duplicadas |
| 2.5 | composed, preparación y validación de cambios | `composition/buildCompose.ts` sobre operation.ts, adaptador tipado de borrador | Mismos pasos, imágenes, límites, números de página y advertencias |
| 2.6 | Secciones de cinta y paneles por herramienta | `tools/{text,shapes,images,marks,signature,redaction}/` según comportamiento real | Cambiar de herramienta conserva selección válida, zoom y foco |
| 2.7 | Coordinación interna de Workspace | `EditorWorkspace.tsx` compuesto con el Workspace común donde sea compatible | Una sola apertura y cierre por vista, miniaturas y lienzo sincronizados |

- [ ] Dejar `EditScreen` como punto de entrada y composición. Conservar una única autoridad para el borrador, selectores por sección y componentes con propiedades pequeñas. Separar estado de vista, selección y contenido. No duplicar el almacén ni crear un contexto global que repinte todas las páginas.
- [ ] Reutilizar geometría, lienzo y capas existentes. Mantener separados color de tinta del documento y tokens de interfaz. Tratar «Tapar con una figura» y redacción permanente como acciones distintas.
- [ ] Extender después el patrón a `AnnotateScreen`, recorte, formularios y firma cuando compartan responsabilidades reales. Pruebas unitarias junto a cada módulo y conservar `screens.test.tsx` para integración.

**Salida**. Modificar un control de texto o el panel de firma sin editar EditScreen, el lienzo ni otras herramientas. Mismas operaciones enviadas, mismo PDF observable, sin pérdida de accesibilidad ni regresión de renderizados al escribir.

## Fase 3 · Sesión de documento en Rust

### Contrato y propiedad

- [ ] Crear `crates/sp-core/src/session/` para identificadores opacos, revisiones, ciclo de vida y préstamos de recursos. Mantener dependencias en una dirección. Los motores consumen recursos resueltos por Rust, sin incorporar Tauri a los crates. Si la coordinación exige importar varios motores, ubicarla en un crate Rust de aplicación separado que dependa de ellos, nunca importar motores desde sp-core.
- [ ] Una sesión por documento de trabajo, vinculada a su ventana. Distinguir `SessionId`, `RevisionId`, `JobId` y el identificador efímero del visor. Guardar en Rust origen validado, copia base privada estable o lectura estable equivalente, revisión activa, historial acotado, recursos en uso, operaciones pendientes y última revisión entregada. La interfaz recibe metadatos mínimos y capacidades, sin rutas temporales.
- [ ] Incorporar adaptadores en `app/src-tauri/src/session.rs`, registro en `lib.rs`, contratos en `app/src/ipc/{types,client}.ts` y estado de presentación en `features/session/`. Mantener los comandos específicos de organización, OCR, edición, firma y conversión. Añadir variantes tipadas para sesión sin romper el modo directo anterior.

| Contrato propuesto | Entrada y garantía |
|---|---|
| session_open / session_status | Origen validado al abrir. Devuelven sesión, revisión, páginas, permisos y estado |
| session_view | Vincula revisión y actor PDFium. Libera vista al desmontar sin cerrar la sesión |
| editor_apply / organize_apply / ocr_apply y equivalentes | Sesión, revisión esperada y opciones concretas. Devuelven trabajo cancelable |
| session_undo / session_redo | Mueven el puntero a una revisión válida con control de concurrencia |
| session_finalize | Revisión confirmada, formato y destino validados. Devuelve recibo solo tras verificar la entrega |
| session_close | Resuelve trabajos, referencias del visor y limpieza de la sesión propia |

Eventos de progreso y fin incluyen sesión, trabajo y revisión de partida. Ignorar eventos obsoletos en React y rechazar escrituras obsoletas en Rust. Probar ventana ajena, identificador caducado, doble clic, cierre durante lectura y dos sesiones del mismo origen. Ningún comando genérico que acepte código, motores arbitrarios o rutas internas.

### Transacción por cambio

1. Validar permisos, revisión, capacidad local, límites y espacio. Admitir un escritor por sesión. Mantener lectura de la última revisión correcta durante la tarea.
2. Ejecutar el motor en la cola con su temporal propio. Mantener PDFium en su actor y las conversiones en ConversionEngine + Registry. Resolver recursos por identificador. No mantener bloqueos durante el trabajo.
3. Comprobar resultado, estructura, páginas y condiciones de la operación. Si falla, se cancela o cambió la revisión, desechar únicamente el candidato y conservar documento, borrador, selección y opciones.
4. Incorporar el candidato verificado al área privada de la sesión antes de soltar el temporal de tarea. Actualizar historial y puntero juntos, invalidar miniaturas por revisión y publicar el evento. Conservar la revisión anterior mientras tenga lectores.
5. Mantener cambios editables como modelos y recursos mientras sea posible. Una transformación que reconstruye el PDF fija una nueva base. Avisar si se pierde editabilidad y permitir volver al estado anterior mediante deshacer. Evitar aplicar dos veces capas o recomprimir en cada vista.
6. Definir cuota en bytes y revisiones con mediciones de fase 0. Eliminar primero cachés regenerables. Avisar antes de recortar historial. Si no hay espacio, conservar la última revisión válida y ofrecer liberar espacio, reintentar o finalizar. No eliminar recursos prestados.

### Privacidad temporal, entrega y cierre

- [ ] Separar temporales de tarea y sesión en almacenamiento local privado fuera de carpetas de sincronización. Verificar permisos, propietario, ausencia de redirecciones y exclusión entre instancias. No usar nombres de documentos reales para carpetas internas. Al iniciar, limpiar solo restos propios comprobados sin sesión viva. Probar enlaces, directorios ajenos y bloqueos de Windows. No prometer borrado físico irrecuperable.
- [ ] Por defecto conservar solo durante la sesión. Recuperación tras caída opcional, desactivada inicialmente, con consentimiento, retención visible, protección local mediante capacidades establecidas de Windows y borrado desde Ajustes. Sin secretos ni documentos sensibles recuperables por defecto. Si no se puede garantizar aislamiento, mantener únicamente recuperación en memoria y documentarlo.
- [ ] Finalizar desde la revisión exacta previsualizada. Validar carpeta y nombre, extensión real y colisiones. Crear temporal de publicación en el volumen de destino, comprobarlo y promoverlo sin reemplazar archivos existentes. No exponer PDF incompleto como éxito. Probar destino ocupado, disco lleno, acceso denegado, cancelación, caída antes del cambio de nombre y doble finalización. Reintentar sin repetir modificaciones.
- [ ] Tras entregar, marcar revisión guardada y ofrecer abrir, mostrar carpeta, seguir trabajando o cerrar. Una edición posterior vuelve a marcar cambios. Cerrar una herramienta conserva sesión. Cerrar sesión o app con cambios ofrece «Finalizar», «Descartar» y «Seguir trabajando». Si se cancela el selector de destino, volver intacto. Coordinar `closing.rs`, procesos hijos y actor antes de liberar temporales.

**Salida**. Pruebas Rust de transición y artefactos, IPC y vista. Ninguna salida visible antes de finalizar. Una salida íntegra después. Original inalterado incluso ante fallos. Deshacer y rehacer después de cambiar de herramienta. Cerrar una pestaña no invalida las demás.

## Fase 4 · Continuidad visible y migración de herramientas

### Primer recorrido vertical

- [ ] Integrar abrir PDF → Editor → Organizar → Comprimir → Finalizar. Conservar las rutas directas mientras se valida el recorrido. Cada adaptador indica si acepta el documento, qué opciones exige y qué cambia. Rust toma la decisión final.
- [ ] Usar `features/workspace/Workspace.tsx` con cabecera estable, selector «Herramientas», miniaturas, lienzo, panel contextual y estado inferior. Mostrar nombre, cambios pendientes, progreso, deshacer, rehacer y **Finalizar** en el mismo lugar. El selector lleva el documento actual. «Abrir otro» es una acción explícita.
- [ ] Confirmar texto en línea y cambios válidos y reversibles al cambiar de panel. Si la operación necesita opciones, es costosa o destructiva, ofrecer «Aplicar y continuar», «Descartar este cambio» o «Volver». Nunca pedir guardar en disco para navegar. Si el borrador es inválido, enfocar el campo correspondiente.
- [ ] Conservar página mediante identidad estable, no índice. Al duplicar asignar identidad nueva. Al borrar seleccionar la página vecina. Tras OCR, recorte, rotación o reordenación actualizar coordenadas y mapeos. Si no hay correspondencia fiable, restablecer selección con aviso. Restaurar zoom, desplazamiento y foco por pestaña.
- [ ] Deshacer primero el borrador activo y luego revisiones de sesión. Una edición nueva invalida la rama de rehacer. Mostrar qué se va a deshacer. Diferenciar cambios sin aplicar, cambios en sesión y copia entregada. El historial local de la sesión no es una lista de procesos configurables.

### Matriz de integración obligatoria

| Grupo | Comportamiento al usarlo en sesión | Condición de aceptación |
|---|---|---|
| Visor, búsqueda, lectura, inspección | Solo lectura de la revisión actual | Sin cambios pendientes por navegar |
| Imágenes, Office, web, EPUB, archivos agrupados | Convertir con registro y recursos locales a la sesión, permitir ordenar antes de combinar | Sin PDFs sueltos intermedios. Informar entradas omitidas |
| Unir, rotar, borrar, organizar, recortar | Actualizar páginas e identidades, admitir añadir fuentes | Revisar marcadores, formularios, rotaciones y recuentos |
| Editar, anotar, rellenar, numerar, marca de agua y firma visual | Reutilizar composición y modelos editables | Al volver no duplicar texto, marcas ni imágenes |
| OCR y compresión | Vista previa o candidato nuevo sobre la revisión activa | Texto buscable, calidad comprobada, cancelar restaura la anterior |
| Extraer y dividir | Elegir seguir con una parte o preparar conjunto para la entrega final | Mostrar partes y orden. ZIP único por defecto para varios resultados si es compatible |
| PDF a Word, Excel, PowerPoint o imágenes | Salidas alternativas en Finalizar, con previsualización de alcance y limitaciones | El PDF de trabajo sigue disponible. No intentar editar el formato externo como PDF |
| Desbloquear, proteger y aplanar | Respetar autorizaciones y claves. Aplicar protección final al entregar. Avisar pérdida de campos interactivos | Comprobar permisos y apertura de la copia. No persistir claves |
| Redacción real y limpieza de privacidad | Confirmar alcance y verificar el contenido eliminado. Limpiar cachés e historial sensible tras confirmación irreversible | No filtrar versiones previas en adjuntos, miniaturas, búsquedas o recuperación |
| PDF/A y firma con certificado | Validar compatibilidad antes de entregar. Firmar al final y verificar el resultado definitivo | Bloquear PDF/A cifrado. No modificar bytes tras firmar ni afirmar validez de una firma previa sin comprobarla |

Si existen firmas previas, advertir antes de modificar y ofrecer conservar el firmado intacto y trabajar en copia. Si se continúa después de firmar, regresar a la revisión previa a la firma con aviso de que se requerirá una nueva firma. Si un formato o motor no admite una combinación, explicar el motivo y conservar el trabajo. No simular éxito parcial.

**Salida**. Ejecutar el recorrido vertical y ampliar por filas. Comprobar cada herramienta inventariada en fase 0, incluidas entradas por arrastre, diálogo, pestaña y apertura desde Windows. Probar más de 16 acciones sucesivas y una composición individual fuera de límite. Una sola decisión de destino por entrega.

## Fase 5 · Inicio y uso cotidiano

- [ ] En `features/home/Home.tsx` sustituir la entrada fija en Convertir por una vista general. Priorizar «Elegir archivos», arrastre, sesiones abiertas y cuatro acciones rápidas configurables. Mantener categorías y Todas. Favoritos por identificador de herramienta. Recientes desactivados inicialmente, con límite, limpieza y gestión de rutas que ya no existen. No almacenar contenido, miniaturas ni estadísticas de uso para personalizar.
- [ ] En `toolInfo.ts` mantener normalización y añadir términos locales por intención. Ordenar nombre exacto, prefijo, sinónimo y descripción. Probar «juntar», «reducir peso», «quitar hojas», «foto a documento», «hacer editable», «tapar datos» y «enviar por correo». Mostrar alternativas si la intención es ambigua. «Tapar datos» debe explicar redacción real. Teclado, Escape, cero resultados y herramientas no disponibles con explicación accesible.
- [ ] En `route.ts` y `drop.ts` conservar orden original y construir una única decisión para grupos mixtos. Mostrar recuentos y elementos incompatibles. Ofrecer «Convertir y unir», «Trabajar por separado» y «Revisar». No navegar por cada grupo. No reemplazar una sesión activa sin ofrecer añadir o abrir aparte. Conservar los casos especiales de imagen de firma, sello y marca de agua.
- [ ] Unificar estados de vacío, carga, error, cancelación y éxito en `features/jobs/` y `ui/`. Mostrar acción, avance real o indeterminado, cancelar y reintentar. Error con causa comprensible, solución y detalles técnicos saneados desplegables. Tras finalizar mostrar tamaño, ahorro real si corresponde, ruta elegida y acciones de continuidad. Anunciar cambios sin interrumpir escritura.
- [ ] Ajustes para atajos personalizables, restauración de valores, detección de conflictos y perfiles por herramienta. Excluir rutas, archivos, certificados, firmas y claves de los perfiles. Actualizar guías de `features/tour/` con el recorrido real y permitir omitirlas.

**Salida**. Abrir un grupo PDF + foto + Word produce una decisión y conserva el orden. Una persona puede encontrar Comprimir por intención, aplicarlo, volver a editar y finalizar sin volver a seleccionar el PDF.

## Fase 6 · Apariencia, accesibilidad y edición avanzada

- [ ] En `styles/tokens.css` y `ui/` conservar vino, crema, Archivo, Inter, Playfair y Space Mono locales. Dar prioridad visual al documento y reservar vino para acción y selección. Ensayar títulos de tarjeta de 14–15 px, descripciones de 13–14 px, auxiliares desde 12 px, controles de 36–40 px y separación de 12–16 px. Ajustar según capturas y pruebas reales. No recortar información esencial.
- [ ] Reforzar contraste de paneles, bordes interactivos, selección y foco en ambos temas. Medir AA para texto y controles. Mantener foco visible y orden lógico entre cinta, miniaturas, documento, propiedades y acciones. Diálogos con retorno de foco, botones indisponibles con motivo alcanzable por teclado, etiquetas y anuncios para Narrador. Permitir hacer sin arrastrar lo que se puede hacer arrastrando.
- [ ] Adaptar paneles plegables y modo lectura a 900 × 600 y al espacio útil real. Si Windows ofrece menos que el mínimo actual, ajustar el mínimo y usar paneles alternos y desbordamiento accesible. Conservar Finalizar visible. Probar 1366 × 768 al 100 y 125 %, 1920 × 1080 al 150 %, 4K al 200 %, alto contraste y teclado exclusivamente.
- [ ] Crear ilustraciones propias discretas para bienvenida, vacío, privacidad, error y éxito. Iconos principales de 24–28 px donde haya espacio. Transiciones de 120–200 ms para paneles y selección, desactivables con reducción de movimiento. Evitar animaciones que retrasen una operación.
- [ ] Completar por módulos las capacidades que falten en el editor. Primero selección múltiple, duplicar, copiar estilo y menú contextual accesible. Después guías, ajuste magnético desactivable, alinear, distribuir y aplicar a rangos de páginas. Cada gesto debe constituir una unidad de deshacer. Validar teclado, zoom, páginas giradas, objetos fuera de límites y estilos mixtos.
- [ ] Añadir capturas reproducibles de WebView2 con datos sintéticos, fuentes listas y animaciones detenidas. Comparar regiones estables, revisar diferencias y complementar con aserciones funcionales. No actualizar referencias automáticamente ante un fallo.

**Salida**. Completar apertura, edición, cambio de herramienta y entrega con teclado y Narrador. Sin acciones inaccesibles, superposición ni pérdida de datos al redimensionar. Adjuntar capturas de ambos temas y mediciones de contraste.

## Fase 7 · Más valor por documento

Implementar cada fila como incremento verificable sobre la misma sesión. Revisar primero capacidades existentes y reutilizar motores, límites y validaciones. Un análisis nunca altera el documento por sí solo.

| Orden | Función y módulos principales | Comprobación antes de habilitar |
|---|---|---|
| 7.1 | Compresión en sp-docops con objetivos de 1, 2, 5, 10 MB y personalizado. Mostrar unidad exacta, tamaño real, ahorro y comparación sincronizada antes/después. Limitar intentos y partir siempre de la misma revisión | Si no alcanza el objetivo, indicar mejor resultado y pérdida estimada. No agrandar ni degradar en silencio. Probar texto, fotos, escaneos y cancelación |
| 7.2 | Inspector local con sp-pdf y sp-docops. Páginas, texto, escaneos, dimensiones, fuentes, imágenes grandes, formularios, metadatos y firmas. Recomendaciones accionables | Distinguir hallazgo, estimación y dato desconocido. No declarar ausencia de riesgos ante un análisis incompleto |
| 7.3 | Limpieza de privacidad selectiva. Metadatos, comentarios, adjuntos, capas y datos ocultos. Informe previo y posterior. Integrar redacción real | Buscar señuelos sintéticos con extracción independiente y revisar visualmente. Avisar si cambia firmas o PDF/A. Bloquear afirmación de limpieza completa si queda material sin verificar |
| 7.4 | OCR por páginas y selección con sp-ocr. Previsualizar giro, enderezado y corrección de escaneos. Detectar texto existente | Comprobar coordenadas, idiomas locales, ausencia de duplicados, cancelación y conservación del resto de páginas |
| 7.5 | Detección asistida de hojas en blanco y duplicadas en sp-organize y sp-pdf. Escala de grises con vista previa | Confirmar candidatas individualmente. Probar páginas casi vacías, sellos débiles y páginas parecidas. Nunca borrar automáticamente |
| 7.6 | Comparar dos documentos o revisiones. Alinear páginas, mostrar inserciones, eliminaciones y cambios de texto e imagen con vistas paralela y superpuesta | Diferenciar cambios de contenido y renderizado. Indicar escaneos sin texto y correspondencias inciertas. Limitar memoria por páginas visibles |
| 7.7 | Lotes y renombrado de copias con patrón, contador, orden y simulación. Imposición de folletos con previsualización, márgenes, páginas en blanco y dúplex | Detectar colisiones antes de entregar. Permitir reintentar fallidos. Probar hojas de 4, 5 y 8 páginas. No imprimir ni sobrescribir originales de forma automática |

**Salida**. Cada opción explica qué cambiará, permite cancelar, conserva la revisión anterior cuando sea seguro y funciona sin servicios externos. Los informes de inspección permanecen dentro de la sesión salvo exportación explícita.

## Fase 8 · Rendimiento, distribución y validación final

- [ ] Repetir mediciones de fase 0. Objetivos orientativos para el equipo de referencia en p95 con al menos 20 muestras por recorrido corto. Arranque frío inferior a 3 s, primera página de PDF convencional en menos de 1 s, página en caché y respuesta visual de controles en menos de 100 ms. Medir también tiempo real de cancelación, memoria y disco con 1.000 páginas y varias pestañas. Registrar desviaciones, no reducir el corpus para cumplir.
- [ ] Si las mediciones lo justifican, virtualizar miniaturas, acotar caché por bytes, cancelar renderizados obsoletos, evitar copias completas vía IPC y cargar paneles bajo demanda. Repetir pruebas tras cada ajuste. Verificar que cerrar sesiones libera memoria, archivos y procesos.
- [ ] Medir instalador, disco instalado, tiempo de instalación y coste por recurso. Mantener Complete como referencia. Evaluar Essential como variante offline si el ahorro compensa mantener dos paquetes. Probar instalación limpia, actualización entre variantes, capacidades ausentes explicadas, desinstalación y funcionamiento desconectado. Ninguna descarga en ejecución. No retirar motores de instalaciones existentes sin elección explícita.
- [ ] Revisar manual, README, política de privacidad, atajos, ayuda contextual, notas de versión, licencias y recursos incluidos. Actualizar `THIRD_PARTY_LICENSES.md` si hay dependencias nuevas justificadas. Conservar una ruta de reversión de versión con preferencias compatibles. No eliminar sesiones ni originales en una migración.

## Pruebas transversales y entrega

### Casos de extremo a extremo

| ID | Recorrido | Resultado observable |
|---|---|---|
| E01 | Contrato del ejemplo inicial, volver atrás y finalizar | Una apertura del original, ninguna petición intermedia de destino, una copia correcta |
| E02 | Foto + Word + PDF, reordenar, OCR, numerar, comprimir | Orden y contenido correctos, temporales limpios |
| E03 | Editar dos pestañas, cancelar OCR en una, cerrar la otra | Sesiones independientes, cambios conservados, ningún resultado tardío aplicado |
| E04 | Sin espacio, carpeta bloqueada, colisión y reintento | Cero sobrescrituras, opción de otro destino, sin duplicar cambios |
| E05 | Cierre normal, caída forzada y reinicio con recuperación activada y desactivada | Cumplimiento de retención, sin rescatar sesiones ajenas ni guardar secretos |
| E06 | Office disponible con enlaces externos, selección automática y reintento | Política estricta respetada en apertura, vista, conversión y cierre |
| E07 | Redactar un identificador, limpiar, exportar y reabrir | Sin texto recuperable del señuelo ni restos en recursos verificados |
| E08 | PDF/A, protección incompatible, certificado, edición posterior | Bloqueo explicado, validación del resultado final y aviso sobre nueva firma |
| E09 | Dividir, extraer, exportar a Office y volver a la sesión | Selección explícita de producto, PDF de trabajo intacto |
| E10 | Solo teclado, zoom alto, tema claro y oscuro, error corregible | Foco recuperable y entrega sin ratón |
| E11 | Cambiar 20 veces de herramienta, deshacer, rehacer y cerrar | Sin duplicaciones, fugas de recursos ni límite artificial de 16 acciones |
| E12 | Instalación limpia sin conexión y actualización desde versión anterior | Privacidad, formatos disponibles y preferencias verificadas |

### Disciplina de ejecución

Por tarea ejecutar formato, pruebas y Clippy de paquetes tocados con un trabajo de compilación. Para componentes compartidos ampliar a todo el workspace y dependientes según AGENTS.md. Ante lectura o escritura comprobar integridad y ante conversiones ejecutar corpus. En frontend ejecutar typecheck y Vitest. Durante la revisión previa Vitest pudo ejecutarse con hilos en Windows. No confundir la muestra de 91 pruebas con la suite completa.

Al cerrar **cada fase**, desde la raíz y en serie, ejecutar y registrar códigos de salida. Usar PowerShell y comprobar cada resultado antes de continuar.

```powershell
$env:CARGO_BUILD_JOBS = "1"
cargo fmt --check
cargo clippy --workspace --all-targets -j 1 -- -D warnings
cargo test --workspace -j 1
pnpm -C app typecheck
pnpm -C app exec vitest run --pool=threads --maxWorkers=1
pnpm -C app build
cargo run -p sp-corpus --release -j 1
pnpm -C app tauri build
```

Probar el instalador resultante en Windows aislado, abrir sin red y ejecutar los casos aplicables en WebView2 real. Validar PDF/A con veraPDF y firmas con un verificador independiente disponible localmente. Registrar pruebas omitidas por falta de recursos o licencia como pendientes. No dar por cerrada una fase sin sus verificaciones. No usar documentos reales en capturas, registros o informes.

### Criterio de éxito y revisión única

- **Integridad**. Cero originales alterados, sobrescrituras, pérdidas silenciosas, entregas incompletas presentadas como éxito o datos cruzados entre sesiones.
- **Privacidad**. Cero conexiones externas observadas bajo política estricta en la matriz ensayada. Sin documentos ni secretos en registros. Historial persistente y recuperación opcionales y controlables.
- **Uso**. Repetir las tareas base con los mismos documentos. Contar selecciones de archivo, diálogos de destino, cambios de pantalla, errores y tiempo hasta completar. Meta del recorrido principal de un PDF a un PDF, una selección inicial, cero recargas manuales y una entrega. Medir localmente en pruebas, sin instrumentar a los usuarios.
- **Mantenibilidad**. Demostrar con un cambio aislado en una herramienta que las demás permanecen independientes. Adjuntar pruebas de contratos y módulos.
- **Valoración**. Repetir las categorías originales con evidencias, incluyendo capturas, tiempos y resultados de uso. Separar mediciones de juicio visual. La puntuación deseada no sustituye una prueba ni se garantiza de antemano.

Entregar juntos instalador probado, resumen de cambios por módulo, informe de pruebas y excepciones, comparativa antes/después, evidencia de privacidad, guía breve del recorrido y riesgos residuales. No se requiere una ronda de aprobación por etapa.
