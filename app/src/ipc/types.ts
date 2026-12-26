// Espejo de los tipos Rust que cruzan el puente IPC (sp-core, sp-pdf y app/src-tauri).
// Mantener sincronizado a mano con: SpError, JobSpec, OutputTarget, JobEvent, DocInfo, Format,
// Capabilities y PendingOpen.

export type ErrorCode =
  | "password"
  | "corrupt_pdf"
  | "no_pages"
  | "no_text"
  | "no_text_found"
  | "nothing_to_extract"
  | "too_large"
  | "unsupported"
  | "engine_unavailable"
  | "engine_failed"
  | "timeout"
  | "cancelled"
  | "invalid_output"
  | "io";

/** Forma serializada de `SpError`; `message` ya viene en español. */
export interface SpErrorPayload {
  code: ErrorCode;
  message: string;
  detail: string | null;
  /** `detail` es una frase en español pensada para el usuario (si no, es técnico: no mostrar). */
  user_detail?: boolean;
  engine?: string;
}

/** Tamaño de página en puntos: [ancho, alto]. */
export type PageSize = [number, number];

export interface DocInfo {
  doc_id: string;
  name: string;
  page_count: number;
  pages: PageSize[];
}

export type OutputTarget = "next_to_input" | { folder: string };

/** Operación de «organize» (espejo de `sp_organize::Operation`, con `op` como etiqueta). */
export type ItemSpec = { source: number; page: number; rotate?: number } | { blank: [number, number] };
export type OrganizeOperation =
  | { op: "merge" }
  | { op: "split"; mode: "each" | { ranges: string[] } }
  | { op: "extract"; pages: string }
  | { op: "delete"; pages: string }
  | { op: "rotate"; rotations: Record<string, number> }
  | { op: "organize"; items: ItemSpec[] };

/** Opciones de una tarea `organize`: la operación y una contraseña (o `null`) por entrada. */
export type OrganizeOptions = OrganizeOperation & { passwords?: (string | null)[] };

export type NumberPosition = "top_left" | "top_center" | "top_right" | "bottom_left" | "bottom_center" | "bottom_right";
export type NumberMargin = "small" | "medium" | "large";
export type NumberFormat = "number" | "of_total";
export type WatermarkInk = "gray" | "black" | "red" | "wine";
export type WatermarkLayout = "center" | "tile";
export type CompressLevel = "normal" | "strong";

/** Puntos de la página tal como la enseña el visor, origen arriba a la izquierda. */
export interface Box2 {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Lo que se pone sobre una página (espejo de `sp_docops::Element`). Colores `#rrggbb`. */
export type PageElement =
  | {
      type: "text";
      at: Box2;
      text: string;
      size: number;
      color: string;
      /** La letra; sin nada, Helvetica normal a la izquierda. */
      family?: "sans" | "serif" | "mono";
      bold?: boolean;
      italic?: boolean;
      underline?: boolean;
      /** Respecto a la línea más larga, que empieza en `at.x`. */
      align?: "left" | "center" | "right";
    }
  /** `source`: índice entre las imágenes de la tarea (las entradas que siguen al PDF). */
  | { type: "image"; at: Box2; source: number }
  | { type: "rect" | "ellipse"; at: Box2; stroke: string | null; fill: string | null; width: number }
  | { type: "line"; from: [number, number]; to: [number, number]; color: string; width: number; arrow: boolean }
  | { type: "ink"; points: [number, number][]; color: string; width: number };

export interface PlacedElement {
  /** Página, desde 1. */
  page: number;
  element: PageElement;
}

/** Una zona que «Redactar» elimina, en puntos del visor de su página (desde 1). */
export interface RedactArea {
  page: number;
  at: Box2;
}

/** Un campo de un formulario (espejo de `sp_docops::Field`). */
export interface FormField {
  id: string;
  label: string;
  /** Desde 1. */
  page: number;
  kind:
    | { type: "text"; multiline: boolean; max_len: number | null }
    | { type: "checkbox" }
    | { type: "radio"; options: string[] }
    /** `options` es lo que se guarda y `labels` lo que se enseña. */
    | { type: "choice"; options: string[]; labels: string[]; editable: boolean; multi: boolean };
  /** Vacío, un texto, `on` en una casilla marcada o las opciones elegidas. */
  value: string[];
  read_only: boolean;
}

/** Una anotación nueva (espejo de `sp_docops::Mark`), en puntos del visor; colores `#rrggbb`. */
export type AnnotationMark =
  | { type: "highlight" | "underline" | "strikeout" | "squiggly"; rects: Box2[]; color: string }
  /** Marca de redacción: tapa, pero no elimina nada hasta que se aplica. */
  | { type: "redact"; rects: Box2[] }
  | { type: "square" | "circle"; at: Box2; color: string; width: number }
  | { type: "line" | "arrow"; from: [number, number]; to: [number, number]; color: string; width: number }
  | { type: "ink"; points: [number, number][]; color: string; width: number }
  /** `at`: esquina superior izquierda del icono. */
  | { type: "note"; at: [number, number]; text: string; color: string };

/** Una anotación que ya está en el PDF: página (desde 1), puesto en la página y huella. */
export interface AnnotationRef {
  page: number;
  index: number;
  key: string;
}

/** Una anotación que se puede quitar (espejo de `sp_docops::Existing`). */
export interface ExistingAnnotation extends AnnotationRef {
  kind: "highlight" | "underline" | "strikeout" | "squiggly" | "redact" | "square" | "circle" | "line" | "ink" | "note";
  /** Dónde se ve, en puntos del visor. */
  at: Box2;
  /** El principio de su comentario (nunca el autor). */
  text: string;
  /** Responde a otra. */
  reply: boolean;
  /** Páginas en las que está (más de una si varias la comparten: quitarla la quita de todas). */
  pages: number[];
}

/** Las líneas de texto de una página, cada una con el recuadro de cada palabra (sin el texto). */
export type TextLines = Box2[][];

/** Una palabra del documento y dónde está, en puntos de la página como la enseña el visor. */
export interface SelectableWord {
  text: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Un párrafo que se puede editar (espejo de `sp_reflow::EditableBlock`), en puntos del visor. */
export interface EditableBlock {
  x: number;
  y: number;
  w: number;
  h: number;
  /** Sus líneas, unidas por un espacio. */
  text: string;
  size: number;
  /** La familia estándar más parecida a su fuente. */
  family: "sans" | "serif" | "mono";
  bold: boolean;
  italic: boolean;
  /** `#rrggbb`. */
  color: string;
  align: "left" | "center" | "right" | "justify";
  /** Paso entre líneas base. */
  line_height: number;
  /** De `y` a la primera línea base. */
  baseline: number;
  /** Letras (sin espacios) que tiene en la página: Rust comprueba que en su caja siguen esas. */
  glyphs: number;
  /** Mezcla tamaños, negrita, cursiva o colores: reescrito, sale con una sola letra. */
  mixed: boolean;
}

/** Los párrafos editables de una página (espejo de `sp_reflow::EditableText`). */
export interface EditableText {
  blocks: EditableBlock[];
  truncated: boolean;
  /** El texto va girado: no se ofrece ninguno. */
  rotated: boolean;
}

/** Un párrafo que cambiar (espejo de `sp_docops::TextEdit`): lo que cae en `at` se quita de la copia. */
export interface TextEditSpec {
  /** Desde 1. */
  page: number;
  at: Box2;
  /** Vacío: el párrafo solo se quita. */
  text: string;
  /** Las letras del párrafo original (`EditableBlock.glyphs`). */
  glyphs: number;
  size: number;
  color: string;
  family: "sans" | "serif" | "mono";
  bold: boolean;
  italic: boolean;
  align: "left" | "center" | "right";
  justify: boolean;
  line_height: number;
  baseline: number;
}

/** El texto seleccionable de una página (espejo de `sp_reflow::SelectableText`). */
export interface SelectableText {
  /** De arriba abajo; en cada línea, de izquierda a derecha. */
  lines: SelectableWord[][];
  /** La página tenía más palabras de las que se devuelven. */
  truncated: boolean;
}

/** Operación de «docops» (espejo de `sp_docops::DocOp`, con `op` como etiqueta). */
export type DocOperation =
  | { op: "protect"; new_password: string }
  | { op: "unlock" }
  | { op: "flatten" }
  | { op: "page_numbers"; position: NumberPosition; margin: NumberMargin; format: NumberFormat; start?: number; pages?: string | null }
  | {
      op: "watermark";
      content: { kind: "text"; text: string; size_pt: number; ink: WatermarkInk } | { kind: "image"; width_percent: number };
      layout: WatermarkLayout;
      angle: 0 | 45;
      opacity: number;
      pages?: string | null;
    }
  | { op: "compress"; level: CompressLevel }
  | { op: "edit" | "sign"; items: PlacedElement[] }
  /**
   * Varias cosas en una copia (espejo de `sp_docops::Compose`): las páginas de la copia y,
   * después, los pasos. `images` de cada paso son índices entre las imágenes de la tarea.
   */
  | { op: "compose"; pages?: ItemSpec[]; steps: ComposeStep[] }
  /** Editar el texto que ya trae el PDF: cada párrafo se quita de la copia y se escribe el nuevo. */
  | { op: "edit_text"; edits: TextEditSpec[] }
  /** Zona en puntos del visor de la página `reference` (desde 1); cada página elegida se recorta por la misma fracción. */
  | { op: "crop"; area: Box2; pages?: string | null; reference?: number }
  /** Sin `keep_text`, cada página de la copia es solo su imagen. */
  | { op: "redact"; areas: RedactArea[]; keep_text: boolean }
  /** Como `redact`, con las marcas de redacción que el PDF ya trae más las de `areas`. */
  | { op: "apply_redactions"; areas: RedactArea[]; keep_text: boolean }
  /** Solo los campos que cambian, por su id y con la forma de `FormField.value`. */
  | { op: "fill_form"; values: Record<string, string[]>; flatten: boolean }
  | { op: "annotate"; add: { page: number; mark: AnnotationMark }[]; remove: AnnotationRef[] }
  /** Copia PDF/A-2b; sin opciones (lo que no se puede llevar a PDF/A se rechaza con el motivo). */
  | { op: "pdf_a" }
  /**
   * Firma digital con el certificado (la entrada que sigue al PDF). Sin `field`, invisible; con él,
   * recuadro visible: `rect` (borde y fondo) o `image` (la entrada que sigue al certificado, `source: 0`).
   * `pfx_password` es la contraseña del certificado: viaja una vez y nunca se conserva.
   */
  | {
      op: "digital_sign";
      field: { page: number; element: SignatureBox } | null;
      reason: string | null;
      location: string | null;
      pfx_password: string;
    };

/** Opciones de una tarea `docops`: la operación y, si el PDF la tiene, su contraseña. */
export type DocopsOptions = DocOperation & { password?: string };

export interface JobSpec {
  tool: string;
  inputs: string[];
  options?: Record<string, unknown>;
  output: OutputTarget;
}

export interface JobOutcome {
  outputs: string[];
  /** Primer motor usado; con varias entradas pueden ser varios: ver `engines`. */
  engine: string | null;
  /** Motores usados, sin repetir y en orden de primer uso. */
  engines: string[];
  /** Avisos para el usuario (entradas omitidas de un ZIP, soporte parcial…). */
  notices?: string[];
}

/** Motor elegido por el usuario (`options.engine_mode` del JobSpec). */
export type EngineMode = "auto" | "libre_office" | "ms_office";

/** Formato de archivo (espejo de `sp_convert::Format`, en minúsculas). */
export type Format =
  | "pdf" | "doc" | "docx" | "odt" | "rtf" | "txt" | "hwp" | "epub" | "pages"
  | "xls" | "xlsx" | "ods" | "csv" | "tsv" | "ppt" | "pptx" | "odp" | "html"
  | "jpg" | "png" | "gif" | "bmp" | "tiff" | "webp" | "heic" | "avif" | "svg" | "zip";

/** Un par origen → destino que algún motor sabe convertir. */
export interface PairCapability {
  from: Format;
  to: Format;
  /** Hay un motor listo ahora mismo. */
  available: boolean;
  engine: string | null;
  /** Motivo técnico si no está disponible (no mostrar tal cual). */
  reason: string | null;
}

/** Estado de un motor de conversión registrado. */
export interface EngineStatus {
  id: string;
  availability: "disabled" | "ready" | "missing" | "unlicensed" | "failed";
  /** Texto técnico (qué falta o por qué falló); no mostrar tal cual. */
  detail: string | null;
}

/** Qué sabe hacer la aplicación (comandos `get_capabilities` y `refresh_engines`). */
export interface Capabilities {
  sources: Format[];
  targets: Format[];
  pairs: PairCapability[];
  engines: EngineStatus[];
}

/** Resultado de `text_status`: páginas (desde 0) sin texto útil. */
export interface TextStatus {
  page_count: number;
  pages_without_text: number[];
  /** El PDF está cifrado (aunque solo tenga contraseña de propietario): el OCR lo rechaza. */
  protected: boolean;
}

/** Idioma de OCR (`ocr_languages`): `source` dice de dónde sale su modelo. */
export interface OcrLanguage {
  code: string;
  name: string;
  source: "bundled" | "user" | "missing";
}

/** Lo que Rust guarda hasta que la interfaz escucha: archivos por abrir y avisos para el usuario. */
export interface PendingOpen {
  files: string[];
  notices: string[];
}

export type JobEvent =
  | { kind: "queued"; id: string }
  | { kind: "progress"; id: string; fraction: number; stage: string }
  | { kind: "done"; id: string; outcome: JobOutcome }
  | { kind: "failed"; id: string; error: SpErrorPayload }
  | { kind: "cancelled"; id: string };

/** El recuadro visible de la firma digital, en puntos del visor de su página. */
export type SignatureBox =
  | { type: "image"; at: Box2; source: 0 }
  | { type: "rect"; at: Box2; stroke: string | null; fill: string | null; width: number };

/** Un paso de `compose`: una operación de las que se pueden encadenar, con sus imágenes. */
export type ComposeStep = (
  | { op: "edit"; items: PlacedElement[] }
  | Extract<DocOperation, { op: "edit_text" | "watermark" | "page_numbers" | "annotate" | "apply_redactions" | "compress" }>
) & { images?: number[] };
