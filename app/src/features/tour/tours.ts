/**
 * Las guías: la general (inicio) y una por herramienta. Cada paso señala una zona marcada con
 * `data-tour` y la explica; un paso sin zona se lee en el centro de la pantalla.
 */

import type { Screen } from "../home/nav";

export interface TourStep {
  /** Valor de `data-tour` de la zona que se enfoca. */
  target?: string;
  title: string;
  text: string;
  /** La zona puede no estar (p. ej. las miniaturas sin un PDF abierto): entonces el paso se salta. */
  optional?: boolean;
}

export interface TourDef {
  id: string;
  /** Cómo se llama lo que explica («Comprimir»). */
  name: string;
  steps: TourStep[];
}

export const GENERAL: TourDef = {
  id: "general",
  name: "Seraphin PDF",
  steps: [
    {
      title: "Bienvenido a Seraphin PDF",
      text: "Aquí conviertes, organizas, editas, firmas y proteges tus PDF. Todo se hace en tu equipo: ningún archivo sale de él. Te enseño dónde está cada cosa en un minuto.",
    },
    {
      target: "home-drop",
      title: "Suelta tus archivos",
      text: "Arrastra un PDF, imágenes o documentos a cualquier parte de la ventana y la app los lleva a donde toca. También puedes elegirlos con «Seleccionar archivos», o usar «Trabajar en sesión» para encadenar varias herramientas y guardar al final.",
    },
    {
      target: "home-categories",
      title: "Categorías",
      text: "Las herramientas están agrupadas por lo que hacen. «Principales» reúne las más usadas; elige una categoría para ver las suyas, o «Todas» para verlas juntas.",
    },
    {
      target: "home-tools",
      title: "Herramientas",
      text: "Cada tarjeta dice qué hace. Si no encuentras algo, escríbelo en el buscador: busca por nombre y por lo que hace.",
    },
    {
      target: "app-open",
      title: "Abrir un PDF",
      text: "Abre un PDF para leerlo. A su lado tendrás un panel con todo lo que puedes hacer con él, sin volver al inicio.",
    },
    {
      target: "app-jobs",
      title: "Tareas",
      text: "Aquí ves el progreso de lo que has lanzado y, al terminar, abres el resultado o su carpeta. Tus originales nunca se modifican: siempre se guarda una copia.",
    },
    {
      target: "app-settings",
      title: "Ajustes",
      text: "El tema claro u oscuro, los motores de conversión, los idiomas del OCR y el registro local de la app.",
    },
    {
      target: "app-guide",
      title: "Guía",
      text: "Cada herramienta tiene su propia guía. Púlsalo en cualquier pantalla para que te la enseñe otra vez.",
    },
  ],
};

interface ToolText {
  name: string;
  /** Qué hace y cómo se usa, en dos o tres frases. */
  intro: string;
  /** Qué hay en el centro. */
  center: string;
  /** Qué se elige en el panel de opciones. */
  options: string;
  /** Qué hay en la barra de arriba, si la herramienta pone algo. */
  ribbon?: string;
}

const PAGE = "El documento, página a página. Lo que ves es lo que se guardará en la copia.";

const TOOLS: Partial<Record<Screen, ToolText>> = {
  merge: {
    name: "Unir",
    intro: "Junta varios PDF en uno solo. Añádelos, ponlos en orden y pulsa «Unir PDF».",
    center: "La lista de PDF, en el orden en que se unirán. Arrástralos o usa las flechas para reordenarlos.",
    options: "Dónde se guarda el PDF unido.",
  },
  split: {
    name: "Dividir",
    intro: "Reparte las páginas de un PDF en varios archivos: por rangos o una página por archivo.",
    center: PAGE,
    options: "Elige el PDF y cómo repartirlo. Cada caja de rangos es un archivo de salida (por ejemplo 1-3, 5, 8-).",
  },
  "extract-pages": {
    name: "Extraer páginas",
    intro: "Saca las páginas que elijas a un PDF nuevo.",
    center: "Las páginas del PDF. Pulsa las que quieras llevarte: se marcan y se escriben solas en el campo.",
    options: "Elige el PDF y escribe las páginas (1-3, 5, 8-), o márcalas en el centro.",
  },
  "delete-pages": {
    name: "Borrar páginas",
    intro: "Quita de una copia las páginas que sobran.",
    center: "Las páginas del PDF. Pulsa las que quieras quitar.",
    options: "Elige el PDF y escribe las páginas que se van, o márcalas en el centro.",
  },
  rotate: {
    name: "Rotar",
    intro: "Gira las páginas que estén de lado y guarda una copia.",
    center: "Las páginas del PDF. Elige una o varias y gíralas con sus botones.",
    options: "Elige el PDF y dónde guardar la copia.",
  },
  organize: {
    name: "Organizar",
    intro: "Reordena, gira, quita o añade páginas, también mezclando varios PDF.",
    center: "Todas las páginas. Arrástralas para cambiar el orden; cada una tiene sus acciones.",
    options: "Los PDF de los que salen las páginas y dónde se guarda la copia.",
  },
  protect: {
    name: "Proteger con contraseña",
    intro: "Guarda una copia cifrada que pide contraseña para abrirse.",
    center: PAGE,
    options: "Escribe la contraseña y elige qué se permite hacer con el PDF.",
  },
  unlock: {
    name: "Desbloquear",
    intro: "Guarda una copia sin contraseña ni restricciones. Necesitas saber la contraseña actual.",
    center: PAGE,
    options: "Elige el PDF y escribe su contraseña.",
  },
  flatten: {
    name: "Aplanar",
    intro: "Fija formularios y anotaciones en la página para que ya no se puedan cambiar.",
    center: PAGE,
    options: "Elige el PDF y dónde guardar la copia.",
  },
  compress: {
    name: "Comprimir",
    intro: "Guarda una copia que pesa menos. Si no consigue reducirla, no guarda nada y te lo dice.",
    center: PAGE,
    options: "Elige cuánto comprimir: más compresión reduce más las imágenes.",
  },
  "page-numbers": {
    name: "Numerar páginas",
    intro: "Escribe el número en las páginas que elijas.",
    center: "La página con el número ya puesto, para que veas dónde queda. Es una vista aproximada.",
    options: "Posición, formato, tamaño y en qué páginas.",
  },
  watermark: {
    name: "Marca de agua",
    intro: "Pone un texto o una imagen sobre cada página.",
    center: "La página con la marca encima, para que veas cómo queda. Es una vista aproximada.",
    options: "El texto o la imagen, su tamaño, inclinación y opacidad, y en qué páginas.",
  },
  crop: {
    name: "Recortar",
    intro: "Elige la parte de la página que se queda. Oculta lo de fuera, pero no lo borra del archivo.",
    center: "Arrastra sobre la página para marcar la zona que se queda. Luego puedes moverla y cambiar su tamaño.",
    options: "Las medidas exactas de la zona y en qué páginas se aplica.",
  },
  forms: {
    name: "Rellenar formularios",
    intro: "Escribe en los campos de un formulario PDF y guarda una copia rellena.",
    center: PAGE,
    options: "Los campos del formulario, uno debajo de otro. Escribe en ellos aquí.",
  },
  "pdf-to-pdfa": {
    name: "PDF a PDF/A",
    intro: "Guarda una copia en PDF/A, el formato para archivar documentos a largo plazo.",
    center: PAGE,
    options: "Elige el PDF y el nivel de PDF/A.",
  },
  "digital-sign": {
    name: "Firmar con certificado",
    intro: "Firma digitalmente con tu certificado. Quien abra el PDF podrá comprobar que es tuyo y que no ha cambiado.",
    center: "Si la firma se ve, arrastra sobre la página para colocar su recuadro.",
    options: "Tu certificado, el aspecto de la firma y sus datos.",
  },
  sign: {
    name: "Firmar",
    intro: "Dibuja, escribe o fotografía tu firma y colócala donde haga falta.",
    center: "Haz clic o arrastra sobre la página para poner la firma. Luego puedes moverla y cambiar su tamaño.",
    options: "Crea o elige tu firma, y ajusta las que ya has colocado.",
  },
  redact: {
    name: "Redactar",
    intro: "Elimina para siempre lo que no debe verse. No es un tachón encima: el contenido desaparece de la copia.",
    center: "Arrastra sobre la página para marcar cada zona. Puedes marcar varias, en varias páginas.",
    options: "Las zonas marcadas y qué copia quieres: con el texto restante intacto o como imagen.",
    ribbon: "Elige si el ratón dibuja zonas nuevas o mueve las que ya hay.",
  },
  annotate: {
    name: "Anotar",
    intro: "Resalta, subraya, tacha, dibuja o deja notas. Son anotaciones: otro lector de PDF las verá y podrá quitarlas.",
    center: "Con una herramienta elegida, arrastra sobre la página. Resaltar y subrayar se ajustan a las palabras.",
    options: "El color y el texto de la anotación elegida, y las que ya tenía el PDF.",
    ribbon: "Las herramientas de anotación. Elige una antes de marcar en la página.",
  },
  "images-to-pdf": {
    name: "Imágenes a PDF",
    intro: "Junta fotos e imágenes en un PDF, en el orden que elijas.",
    center: "Las imágenes, en el orden en que irán. Usa las flechas para reordenarlas.",
    options: "Tamaño de página, márgenes y si van todas en un solo PDF.",
  },
  "pdf-to-images": {
    name: "PDF a imagen",
    intro: "Guarda cada página como imagen, o saca las imágenes que contiene el PDF.",
    center: PAGE,
    options: "Qué obtener, el formato y la calidad.",
  },
  "from-pdf": {
    name: "Desde PDF",
    intro: "Pasa un PDF a Word, Excel o PowerPoint para seguir trabajando en él.",
    center: PAGE,
    options: "El formato de salida y sus ajustes. Aquí mismo verás el resultado cuando termine.",
  },
  "ocr-pdf": {
    name: "PDF con OCR",
    intro: "Reconoce el texto de un PDF escaneado para poder buscarlo y seleccionarlo. Las páginas se ven igual.",
    center: PAGE,
    options: "Los idiomas del documento. Aquí verás también el resultado.",
  },
  "to-pdf": {
    name: "Convertir a PDF",
    intro: "Convierte documentos, hojas de cálculo, presentaciones y páginas web a PDF.",
    center: "Suelta aquí los archivos o añádelos. Cada uno dice si se puede convertir.",
    options: "Lo que hace la herramienta. El progreso y el resultado están en Tareas.",
  },
};

function toolTour(screen: Screen, t: ToolText): TourDef {
  const steps: TourStep[] = [
    { title: t.name, text: t.intro },
    { target: "ws-file", title: "Archivo", text: "El PDF con el que trabajas. Elige otro aquí o suéltalo en la ventana.", optional: true },
    { target: "ws-options", title: "Opciones", text: `${t.options} Todo lo que se puede ajustar está en este panel.` },
    { target: "ws-center", title: "Documento", text: t.center },
    { target: "ws-pages", title: "Páginas", text: "Las miniaturas. Pulsa una para ir a esa página.", optional: true },
  ];
  if (t.ribbon) steps.push({ target: "ws-ribbon", title: "Herramientas", text: t.ribbon, optional: true });
  steps.push(
    { target: "ws-action", title: "Acción", text: "Cuando todo esté listo, lánzala aquí. Se guarda una copia: tu original no se toca." },
    {
      target: "ws-status",
      title: "Estado y salida",
      text: "A la izquierda, qué falta para poder empezar y, al terminar, el resultado con sus botones. A la derecha, dónde se guarda la copia.",
    },
  );
  return { id: screen, name: t.name, steps };
}

const EDIT: TourDef = {
  id: "edit",
  name: "Editar PDF",
  steps: [
    {
      title: "Editar PDF",
      text: "El editor completo: texto, imágenes, formas, firma, páginas, marca de agua y redacción, todo sobre una copia. Nada cambia en tu original.",
    },
    {
      target: "edit-ribbon",
      title: "Cinta de opciones",
      text: "Las herramientas, por pestañas. En «Archivo» abres otro PDF y guardas la copia; a la derecha, el zoom y «Guardar copia».",
    },
    { target: "edit-pages", title: "Páginas", text: "Las miniaturas. Desde aquí añades, duplicas, quitas y reordenas páginas.", optional: true },
    {
      target: "edit-center",
      title: "Página",
      text: "Elige una herramienta y haz clic o arrastra sobre la página. Lo colocado se mueve con el ratón o con las flechas.",
    },
    { target: "edit-props", title: "Propiedades", text: "Lo que se puede cambiar del elemento elegido: texto, tipo de letra, color, tamaño y posición.", optional: true },
    { target: "edit-status", title: "Estado", text: "Qué hay sin guardar y, al guardar, el resultado con sus botones para abrirlo." },
  ],
};

const VIEWER: TourDef = {
  id: "viewer",
  name: "Documentos",
  steps: [
    { title: "Tus documentos abiertos", text: "Cada PDF que abres tiene su pestaña. Aquí lo lees y decides qué hacer con él." },
    { target: "viewer-doc", title: "Documento", text: "Desplázate para leer. El texto se puede seleccionar y copiar; Ctrl + rueda cambia el zoom." },
    { target: "viewer-pages", title: "Páginas", text: "Las miniaturas. Pulsa una para ir a esa página.", optional: true },
    {
      target: "viewer-tools",
      title: "Qué quieres hacer",
      text: "Todo lo que la app puede hacer con este PDF. Elige una herramienta y se abre con el archivo ya cargado, sin volver a pedirte la contraseña.",
      optional: true,
    },
  ],
};

/** La guía de una pantalla; `null` si no tiene. */
export function tourFor(screen: Screen): TourDef | null {
  if (screen === "home") return GENERAL;
  if (screen === "edit") return EDIT;
  if (screen === "viewer") return VIEWER;
  const tool = TOOLS[screen];
  return tool ? toolTour(screen, tool) : null;
}
