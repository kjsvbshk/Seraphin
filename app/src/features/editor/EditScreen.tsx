/**
 * «Editar PDF»: el espacio de trabajo. Arriba, «Archivo», las pestañas y la cinta de grupos de
 * iconos; a la izquierda, las miniaturas; en el centro, la página; a la derecha, las propiedades
 * de lo elegido; abajo, el estado de la copia. Lo colocado vive en `store.ts` y solo llega a un
 * PDF al guardar la copia (el original no se toca).
 */

import {
  AlignCenter,
  AlignLeft,
  AlignRight,
  ArrowDown,
  ArrowDownToLine,
  ArrowRight,
  ArrowUp,
  ArrowUpToLine,
  Bold,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Circle,
  CircleAlert,
  ClipboardPaste,
  Copy,
  CopyPlus,
  Droplets,
  Eraser,
  Hash,
  Highlighter,
  Image as ImageIcon,
  Italic,
  Loader2,
  Lock,
  LockOpen,
  Maximize,
  Minus,
  MousePointer2,
  PanelLeft,
  PanelRight,
  Pencil,
  Plus,
  Redo2,
  RemoveFormatting,
  Save,
  ShieldCheck,
  Scissors,
  Slash,
  Spline,
  Square,
  SquareDashed,
  Strikethrough,
  TextCursorInput,
  TextSelect,
  Trash2,
  Type,
  Underline,
  Undo2,
  type LucideIcon,
} from "lucide-react";
import { useCallback, useEffect, useId, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { listAnnotations, revealInFolder, saveSignatureImage } from "../../ipc/client";
import { pickFolder, pickPdfs } from "../../ipc/native";
import type { AnnotationMark, ComposeStep, DocOperation, ItemSpec, PageSize } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { FOCUS_RING } from "../../ui/focus";
import { inputCls } from "../../ui/Field";
import { engineReady, useCapabilities } from "../capabilities/store";
import { buildDocSpec } from "../docops/operation";
import { useDocTask } from "../docops/parts";
import { fileName, useNav } from "../home/nav";
import { errorText } from "../ocr/store";
import { addPdfs, itemStatus, PasswordGate, useOrganizeList } from "../organize/parts";
import { useOrganize, type PdfItem } from "../organize/store";
import { selectedRects } from "../text/selection";
import { usePageText } from "../text/usePageText";
import { pathKey, useViewer, type Zoom } from "../viewer/store";
import { stepZoom } from "../viewer/Toolbar";
import { Check, ColorField, ImagePicker } from "./fields";
import { DEFAULT_FONT, FAMILIES, fontOf, textWith, withFont, type Align, type Family, type Font, type TextElement } from "./font";
import { bounds, type Geometry, type Point } from "./geometry";
import { buildEditorOperation, itemsProblem, LIMITS } from "./operation";
import { PageEditor, type Creation, type DrawTool, type EditorItem } from "./PageEditor";
import { EditorGuard, GeometryFields, guardChange, NumberField, Warning } from "./parts";
import { imageBox, newBox, newLine } from "./placing";
import { hasWork, isDirty, useEditor, type EditorElement, type PageSlot, type PlacedItem } from "./store";
import { DEFAULT_NUMBERS, DEFAULT_WATERMARK, NumbersPanel, PageOverlay, WatermarkPanel } from "./workspace/PagePanels";
import { PAPER } from "./signature";
import { ElementVisual, textBox, textStyle } from "./visuals";
import { ApplyRedactionDialog, type RedactionCount } from "./workspace/ApplyRedaction";
import { TextBlocksLayer, toTextEdit, usePageBlocks, type PageBlocksState } from "./workspace/TextBlocks";
import { FileMenu, RibbonButton, RibbonGroup, RibbonTabs, type FileMenuItem } from "./workspace/Ribbon";
import { Thumbnails } from "./workspace/Thumbnails";

type Tool = "select" | "text" | "image" | "rect" | "ellipse" | "line" | "arrow" | "ink" | "cover" | "blackout" | "redact_zone" | "edit_text";

interface ToolDef {
  value: Tool;
  label: string;
  draw: DrawTool;
  icon: LucideIcon;
}

/** Las herramientas de «Insertar», por grupos de la cinta. */
const TOOL_GROUPS: { label: string; tools: ToolDef[] }[] = [
  { label: "Selección", tools: [{ value: "select", label: "Seleccionar", draw: "select", icon: MousePointer2 }] },
  // El texto que ya trae el PDF: se reescribe en su sitio y el viejo sale de la copia.
  { label: "Texto del PDF", tools: [{ value: "edit_text", label: "Editar texto", draw: "select", icon: TextCursorInput }] },
  {
    label: "Contenido",
    tools: [
      { value: "text", label: "Texto", draw: "box", icon: Type },
      { value: "image", label: "Imagen", draw: "box", icon: ImageIcon },
    ],
  },
  {
    label: "Formas",
    tools: [
      { value: "rect", label: "Rectángulo", draw: "box", icon: Square },
      { value: "ellipse", label: "Elipse", draw: "box", icon: Circle },
      { value: "line", label: "Línea", draw: "line", icon: Slash },
      { value: "arrow", label: "Flecha", draw: "line", icon: ArrowRight },
      { value: "ink", label: "Dibujo", draw: "ink", icon: Pencil },
    ],
  },
  { label: "Corregir", tools: [{ value: "cover", label: "Tapar y reescribir", draw: "box", icon: Eraser }] },
];
/** Las de «Proteger»: tapar con una figura (el texto sigue debajo) y marcar una zona para redactar. */
const BLACKOUT: ToolDef = { value: "blackout", label: "Tapar con una figura", draw: "box", icon: Square };
const REDACT_ZONE: ToolDef = { value: "redact_zone", label: "Marcar una zona", draw: "box", icon: SquareDashed };
const TOOLS = [...TOOL_GROUPS.flatMap((g) => g.tools), BLACKOUT, REDACT_ZONE];

const TABS = [
  { id: "home", label: "Inicio" },
  { id: "insert", label: "Insertar" },
  { id: "page", label: "Página" },
  { id: "protect", label: "Proteger" },
  { id: "view", label: "Vista" },
];

type TextMark = "highlight" | "underline" | "strikeout" | "squiggly";
const MARKS: { value: TextMark; label: string; icon: LucideIcon }[] = [
  { value: "highlight", label: "Destacar texto", icon: Highlighter },
  { value: "underline", label: "Subrayar texto", icon: Underline },
  { value: "strikeout", label: "Tachar texto", icon: Strikethrough },
  { value: "squiggly", label: "Subrayado ondulado", icon: Spline },
];
const HIGHLIGHT = "#ffd400";
const NO_REDACTIONS: RedactionCount = { count: 0, pages: [] };

const ALIGNS: { value: Align; label: string; icon: LucideIcon }[] = [
  { value: "left", label: "Alinear a la izquierda", icon: AlignLeft },
  { value: "center", label: "Centrar", icon: AlignCenter },
  { value: "right", label: "Alinear a la derecha", icon: AlignRight },
];
/** Un campo de la cinta, de la altura de sus botones. */
const FONT_FIELD =
  "h-7 rounded border border-app-line bg-app-card px-1.5 text-xs text-app-text outline-none focus:border-brand-wine-hi disabled:pointer-events-none disabled:opacity-40";

/** Cuánto se desplaza lo pegado o duplicado, en puntos. */
const PASTE_OFFSET = 12;
const UNAVAILABLE = "Esta herramienta no está disponible en este equipo.";
const WARNING =
  "Lo nuevo queda debajo de las anotaciones y los campos de formulario que ya tenga la página. Tapar no borra lo que hay debajo: sigue en el archivo; para eliminarlo de verdad está Redactar.";

const INK = "#000000";
/** Con qué se subraya y se tacha si no se elige color. */
const MARK_INK = "#cc1a1a";
const STROKE = 2;

function elementName({ element }: PlacedItem): string {
  switch (element.type) {
    case "text":
      return `Texto «${element.text.slice(0, 30)}»`;
    case "image":
      return `Imagen ${element.stamp.name}`;
    case "rect":
      return "Rectángulo";
    case "ellipse":
      return "Elipse";
    case "line":
      return element.arrow ? "Flecha" : "Línea";
    case "ink":
      return "Dibujo";
  }
}

/** Añade lo que la herramienta crea con esa geometría; devuelve el id del elemento elegido. */
function addElement(tool: Tool, page: number, size: PageSize, geometry: Geometry, how: Creation, font: Font): string | undefined {
  const { add, stamp } = useEditor.getState();
  if ("points" in geometry) {
    return add(page, { type: "ink", points: geometry.points, color: INK, width: STROKE });
  }
  if ("from" in geometry) {
    const line = newLine(geometry, how, size);
    return add(page, { type: "line", ...line, color: INK, width: STROKE, arrow: tool === "arrow" });
  }
  const { at } = geometry;
  switch (tool) {
    case "text": {
      const box = textBox(at.x, at.y, "Texto", font.size, font.family);
      const corner = how.centered ? newBox(at, how, [box.w, box.h], size) : at;
      return add(page, textWith(corner.x, corner.y, "Texto", font));
    }
    case "image":
      if (!stamp) {
        useNav.getState().setNotice("Elige primero una imagen.");
        return undefined;
      }
      return add(page, { type: "image", at: imageBox(at, how, stamp, 200, size), stamp });
    case "rect":
    case "ellipse":
      return add(page, { type: tool, at: newBox(at, how, [150, 60], size), stroke: INK, fill: null, width: STROKE });
    case "blackout":
      return add(page, { type: "rect", at: newBox(at, how, [150, 20], size), stroke: null, fill: INK, width: 0 });
    case "cover": {
      const box = newBox(at, how, [150, 20], size);
      add(page, { type: "rect", at: box, stroke: null, fill: PAPER, width: 0 });
      return add(page, textWith(box.x, box.y, "Texto", { ...font, size: Math.min(LIMITS.fontSize, Math.max(1, Math.round(box.h * 0.8))) }));
    }
    default:
      return undefined;
  }
}

function ElementFields({ item, page, textRef }: { item: PlacedItem; page: PageSize; textRef: React.RefObject<HTMLTextAreaElement | null> }) {
  const textId = useId();
  const { element } = item;
  const set = (next: EditorElement) => useEditor.getState().update(item.id, next);

  return (
    <div className="flex flex-col gap-3">
      {element.type === "text" && (
        <>
          <div className="space-y-1.5">
            <label htmlFor={textId} className="block text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">
              Texto del elemento
            </label>
            <textarea
              id={textId}
              ref={textRef}
              rows={3}
              className={inputCls}
              value={element.text}
              onChange={(e) => set(retyped(element, e.target.value))}
            />
          </div>
          <NumberField
            label="Tamaño en puntos"
            value={element.size}
            min={1}
            max={LIMITS.fontSize}
            onChange={(size) => set(withFont(element, { size }))}
          />
          <ColorField label="Color" value={element.color} onChange={(color) => set({ ...element, color })} />
        </>
      )}
      {(element.type === "rect" || element.type === "ellipse") && (
        <>
          <div className="flex flex-wrap items-center gap-4">
            <Check
              label="Borde"
              checked={Boolean(element.stroke)}
              onChange={(on) => set({ ...element, stroke: on ? INK : null, width: on && !element.width ? STROKE : element.width })}
            />
            {element.stroke && <ColorField label="Color del borde" value={element.stroke} onChange={(stroke) => set({ ...element, stroke })} />}
            <Check label="Relleno" checked={Boolean(element.fill)} onChange={(on) => set({ ...element, fill: on ? PAPER : null })} />
            {element.fill && <ColorField label="Color del relleno" value={element.fill} onChange={(fill) => set({ ...element, fill })} />}
          </div>
          {element.stroke && (
            <NumberField label="Grosor" value={element.width} min={0.5} max={LIMITS.width} onChange={(width) => set({ ...element, width })} />
          )}
        </>
      )}
      {(element.type === "line" || element.type === "ink") && (
        <>
          <ColorField label="Color" value={element.color} onChange={(color) => set({ ...element, color })} />
          <NumberField label="Grosor" value={element.width} min={0.5} max={LIMITS.width} onChange={(width) => set({ ...element, width })} />
        </>
      )}
      {element.type === "line" && <Check label="Punta de flecha" checked={element.arrow} onChange={(arrow) => set({ ...element, arrow })} />}
      <GeometryFields
        columns={2}
        geometry={element}
        page={page}
        resizable={element.type !== "text"}
        anchorOnly={element.type === "text"}
        keepRatio={element.type === "image"}
        onChange={(geometry) => set({ ...element, ...geometry } as EditorElement)}
      />
      <div className="flex justify-end">
        <Button onClick={() => useEditor.getState().remove(item.id)}>Borrar elemento</Button>
      </div>
    </div>
  );
}

/** El mismo texto con otras letras (y su recuadro, que sale de ellas). */
const retyped = (element: TextElement, text: string): TextElement => ({
  ...element,
  text,
  at: textBox(element.at.x, element.at.y, text, element.size, element.family),
});

/** El campo que ocupa el sitio de un texto mientras se escribe en él, con su misma letra. */
function InlineText({
  element,
  scale,
  onText,
  onEnd,
}: {
  element: TextElement;
  scale: number;
  onText: (text: string) => void;
  /** `refocus`: se acabó con el teclado y el foco vuelve al elemento. */
  onEnd: (refocus: boolean) => void;
}) {
  const field = useRef<HTMLTextAreaElement>(null);
  // Al abrirlo queda todo elegido: teclear sustituye, las flechas llevan a un punto.
  useEffect(() => {
    field.current?.focus();
    field.current?.select();
  }, []);
  return (
    <textarea
      ref={field}
      aria-label="Escribir el texto"
      value={element.text}
      wrap="off"
      spellCheck={false}
      onChange={(e) => onText(e.target.value)}
      onBlur={() => onEnd(false)}
      onPointerDown={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          onEnd(true);
        } else if (!(e.ctrlKey || e.metaKey)) {
          // Las teclas son del texto: ni mueven ni borran el elemento. Ctrl+S sí llega.
          e.stopPropagation();
        }
      }}
      className="block resize-none select-text overflow-hidden whitespace-pre border-0 bg-transparent p-0 outline-dashed outline-1 outline-offset-1 outline-brand-wine-hi"
      style={{
        ...textStyle(element, scale),
        caretColor: element.color,
        // Con sitio para la letra siguiente.
        width: (element.at.w + element.size) * scale,
        height: element.at.h * scale,
      }}
    />
  );
}

interface Editing {
  id: string;
  onText: (text: string) => void;
  onEnd: (refocus: boolean) => void;
}

const toEditorItem = (item: PlacedItem, editing?: Editing): EditorItem => {
  const { element } = item;
  return {
    editing:
      editing && element.type === "text"
        ? (scale) => <InlineText element={element} scale={scale} onText={editing.onText} onEnd={editing.onEnd} />
        : undefined,
    id: item.id,
    page: item.page,
    geometry: element,
    label: elementName(item),
    locked: item.locked,
    keepRatio: element.type === "image",
    resizable: element.type !== "text",
    anchorOnly: element.type === "text",
    render: (scale) => <ElementVisual element={element} scale={scale} />,
  };
};

/**
 * La geometría desplazada para una copia y metida en la página `[width, height]`, que puede ser
 * otra y más pequeña que la de origen. De un texto solo cuenta la esquina (su recuadro es estimado).
 */
function shiftedInto(element: EditorElement, [width, height]: PageSize): Geometry {
  const box = bounds(element);
  const [w, h] = element.type === "text" ? [1, 1] : [box.w, box.h];
  const fit = (at: number, length: number, limit: number) => Math.max(0, Math.min(at + PASTE_OFFSET, limit - length));
  const dx = fit(box.x, w, width) - box.x;
  const dy = fit(box.y, h, height) - box.y;
  const move = ([x, y]: Point): Point => [x + dx, y + dy];
  if ("points" in element) return { points: element.points.map(move) };
  if ("from" in element) return { from: move(element.from), to: move(element.to) };
  return { at: { ...element.at, x: element.at.x + dx, y: element.at.y + dy } };
}

/** Añade una copia de `element` en `page`, desplazada, y la deja elegida. */
function addCopy(element: EditorElement, page: number, size: PageSize): EditorElement {
  const copy = { ...element, ...shiftedInto(element, size) } as EditorElement;
  useEditor.getState().add(page, copy);
  return copy;
}

/** Todo en una copia: primero las páginas y, sobre ellas, los elementos (con sus imágenes). */
function composed(
  {
    layout,
    watermark,
    numbers,
    marks,
    textEdits,
  }: Pick<ReturnType<typeof useEditor.getState>, "layout" | "watermark" | "numbers" | "marks" | "textEdits">,
  built: { op: DocOperation; images: string[] },
  /** Lo que cierra la cadena (aplicar la redacción). */
  closing?: ComposeStep,
): DocOperation {
  const pages: ItemSpec[] | undefined = layout?.map((slot) => ("source" in slot ? { source: 0, page: slot.source } : { blank: slot.blank }));
  const edit = built.op;
  const steps: ComposeStep[] = [];
  // Primero el texto del PDF: lo demás se pinta sobre la página ya reescrita.
  if (textEdits.length > 0) steps.push({ op: "edit_text", edits: textEdits.map(toTextEdit) });
  if (edit.op === "edit" && edit.items.length > 0) steps.push({ op: "edit", items: edit.items, images: built.images.map((_, i) => i) });
  if (watermark) {
    const { text, size, ink, ...rest } = watermark;
    steps.push({ op: "watermark", content: { kind: "text", text, size_pt: size, ink }, ...rest });
  }
  if (numbers) steps.push({ op: "page_numbers", ...numbers });
  // Las anotaciones, al final: van encima de todo lo demás.
  if (marks.length > 0) steps.push({ op: "annotate", add: marks.map(({ page, mark }) => ({ page, mark })), remove: [] });
  if (closing) steps.push(closing);
  return { op: "compose", ...(pages && { pages }), steps };
}

/** Controles que no escriben texto: en ellos los atajos siguen siendo del editor. */
const NOT_TEXT = new Set(["checkbox", "radio", "color", "range", "button", "submit", "reset", "file"]);
const inField = (target: EventTarget | null) => {
  if (!(target instanceof HTMLElement)) return false;
  if (target instanceof HTMLInputElement) return !NOT_TEXT.has(target.type);
  return target.isContentEditable || target.tagName === "TEXTAREA" || target.tagName === "SELECT";
};

/** Abre el selector y cambia de PDF; cancelar o elegir el mismo no cambia (ni pierde) nada. */
async function choosePdf(item: PdfItem | undefined): Promise<void> {
  try {
    const [path] = await pickPdfs(false);
    if (path && !(item && pathKey(path) === pathKey(item.path))) guardChange(() => addPdfs("edit", [path]));
  } catch {
    useNav.getState().setNotice("No se pudo abrir el selector de archivos.");
  }
}

/** La cinta es una barra de herramientas: las flechas llevan de un control al siguiente. */
function ribbonKey(e: ReactKeyboardEvent<HTMLDivElement>) {
  if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
  if (inField(e.target)) return;
  const controls = [...e.currentTarget.querySelectorAll<HTMLElement>("button:not(:disabled)")];
  const at = controls.indexOf(document.activeElement as HTMLElement);
  if (at < 0) return;
  e.preventDefault();
  controls[(at + (e.key === "ArrowRight" ? 1 : -1) + controls.length) % controls.length]?.focus();
}

/** Una acción sobre la página actual, bajo las miniaturas: palabra corta a la vista, nombre entero para el lector. */
function PageAction({ label, text, disabled, onClick }: { label: string; text: string; disabled?: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={onClick}
      className={`rounded border border-app-line bg-app-card px-1.5 py-1 text-[10px] font-semibold text-app-text hover:border-brand-wine-hi disabled:pointer-events-none disabled:opacity-40 ${FOCUS_RING}`}
    >
      {text}
    </button>
  );
}

/** Qué decir con «Editar texto» cogido, según lo que se sepa de los párrafos de la página. */
function editTextHelp(state: PageBlocksState | "blank" | undefined, mixed: boolean): string {
  const other = "Para cambiar lo que se ve ahí usa «Tapar y reescribir».";
  if (state === "blank") return "Esta página está en blanco: no tiene texto que editar.";
  if (!state || state.status === "loading") return "Buscando los párrafos de la página…";
  if (state.status === "error") return `No se pudo leer el texto de esta página. ${other}`;
  if (state.found.rotated) return `El texto de esta página va girado y no se puede editar en su sitio. ${other}`;
  if (state.found.blocks.length === 0) return `Esta página no tiene texto que se pueda editar (puede ser un escaneado). ${other}`;
  if (mixed)
    return "Uno de los párrafos editados de esta página mezcla negritas, tamaños o colores: en la copia saldrá entero con una sola letra. El resto de la página no se recoloca.";
  return "Haz clic en un párrafo para reescribirlo. El texto antiguo se elimina de la copia y el nuevo se escribe con una letra estándar parecida; el resto de la página no se recoloca.";
}

const unsavedText = (count: number, pagesChanged: boolean, marked: boolean, numbered: boolean, rewritten = 0) => {
  const parts = [
    rewritten > 0 ? `${rewritten} ${rewritten === 1 ? "párrafo editado" : "párrafos editados"}` : "",
    count > 0 ? `${count} ${count === 1 ? "elemento" : "elementos"}` : "",
    pagesChanged ? "páginas cambiadas" : "",
    marked ? "marca de agua" : "",
    numbered ? "números de página" : "",
  ].filter(Boolean);
  return `${parts.join(", ")} sin guardar`;
};

function Workspace({ item }: { item: PdfItem | undefined }) {
  const panelId = useId();
  const [page, setPage] = useState(1);
  const [tool, setTool] = useState<Tool>("select");
  const [tab, setTab] = useState("home");
  const [zoom, setZoom] = useState<Zoom>("fit");
  const [thumbs, setThumbs] = useState(true);
  const [props, setProps] = useState(true);
  /** Qué enseña el panel de la derecha. */
  const [side, setSide] = useState<"element" | "watermark" | "numbers">("element");
  const marks = useEditor((s) => s.marks);
  const textEdits = useEditor((s) => s.textEdits);
  /** El color del marcado, si se ha elegido uno; si no, amarillo al destacar y rojo en lo demás. */
  const [markColor, setMarkColor] = useState<string | null>(null);
  const watermark = useEditor((s) => s.watermark);
  const numbers = useEditor((s) => s.numbers);
  const [preparing, setPreparing] = useState(false);
  /** La letra del próximo texto. */
  const [nextFont, setNextFont] = useState<Font>(DEFAULT_FONT);
  /** El texto en el que se está escribiendo sobre la página. */
  const [editingId, setEditingId] = useState<string | null>(null);
  /** El elemento al que vuelve el foco al dejar de escribir con el teclado. */
  const refocus = useRef<string | null>(null);
  const stamp = useEditor((s) => s.stamp);
  const items = useEditor((s) => s.items);
  const selectedId = useEditor((s) => s.selectedId);
  const revision = useEditor((s) => s.revision);
  const canUndo = useEditor((s) => s.past.length > 0);
  const canRedo = useEditor((s) => s.future.length > 0);
  const clipboard = useEditor((s) => s.clipboard);
  const dirty = useEditor(isDirty);
  const textRef = useRef<HTMLTextAreaElement>(null);
  const ready = engineReady(useCapabilities((s) => s.caps?.engines), "qpdf");
  const task = useDocTask(item, String(revision));
  const state = task.job?.estado;

  // Elegir (o soltar) una imagen deja la herramienta lista para colocarla.
  const [seen, setSeen] = useState(stamp);
  if (seen !== stamp) {
    setSeen(stamp);
    if (stamp) {
      setTool("image");
      setTab("insert");
    }
  }

  // Un resultado visible es el de lo que se ve (si se cambia algo, deja de mostrarse).
  useEffect(() => {
    if (state === "hecho") useEditor.getState().markApplied(useEditor.getState().revision);
  }, [state]);

  const itemPages = item?.status === "ready" ? item.pages : undefined;
  const layout = useEditor((s) => s.layout);
  // Las páginas de la copia: las del documento o, si se han tocado, las que diga `layout`.
  const slots = useMemo<PageSlot[]>(() => layout ?? (itemPages ?? []).map((_, i) => ({ source: i + 1 })), [layout, itemPages]);
  const pages = useMemo<PageSize[]>(
    () => slots.map((slot) => ("source" in slot ? (itemPages?.[slot.source - 1] ?? [1, 1]) : slot.blank)),
    [slots, itemPages],
  );
  const sources = useMemo(() => (layout ? slots.map((slot) => ("source" in slot ? slot.source - 1 : null)) : undefined), [layout, slots]);
  const total = pages.length;
  const current = Math.min(Math.max(1, page), Math.max(1, total));
  const size: PageSize = pages[current - 1] ?? [1, 1];
  const selected = items.find((i) => i.id === selectedId);
  const editor = useEditor.getState();

  // Elegir un elemento enseña sus propiedades. Ajuste durante el render.
  const [seenSelected, setSeenSelected] = useState(selectedId);
  if (seenSelected !== selectedId) {
    setSeenSelected(selectedId);
    if (selectedId) setSide("element");
  }
  // Lo que ya no está (se quitó o se deshizo) no tiene panel.
  const panel = (side === "watermark" && !watermark) || (side === "numbers" && !numbers) ? "element" : side;
  const openPanel = (which: "watermark" | "numbers") => {
    if (which === "watermark" && !watermark) editor.setWatermark(DEFAULT_WATERMARK);
    if (which === "numbers" && !numbers) editor.setNumbers(DEFAULT_NUMBERS);
    editor.select(null);
    setSide(which);
    setProps(true);
  };

  // La letra que enseña «Fuente»: la del texto elegido o, sin él, la del próximo texto.
  const chosenText = selected?.element.type === "text" ? { id: selected.id, element: selected.element, locked: Boolean(selected.locked) } : null;
  const font = chosenText ? fontOf(chosenText.element) : nextFont;
  const setFont = (patch: Partial<Font>) => {
    if (chosenText) editor.update(chosenText.id, withFont(chosenText.element, patch));
    else setNextFont({ ...nextFont, ...patch });
  };
  // Solo se escribe en el texto elegido: elegir otra cosa o cambiar de página lo deja.
  const writingId = chosenText && !chosenText.locked && chosenText.id === editingId ? chosenText.id : null;

  const stopWriting = (toElement: boolean) => {
    if (!editingId) return;
    setEditingId(null);
    const found = useEditor.getState().items.find((i) => i.id === editingId);
    // Un texto que se deja vacío no se queda como un elemento invisible.
    if (found?.element.type === "text" && found.element.text.trim() === "") useEditor.getState().remove(editingId);
    else if (toElement) refocus.current = editingId;
  };
  const write = (id: string) => {
    const found = useEditor.getState().items.find((i) => i.id === id);
    if (found?.element.type === "text" && !found.locked) setEditingId(id);
  };

  // Todo lo tecleado de una vez es un solo paso de deshacer.
  useEffect(() => {
    if (!writingId) return;
    useEditor.getState().beginGesture(writingId);
    return () => useEditor.getState().endGesture();
  }, [writingId]);

  useEffect(() => {
    if (editingId || !refocus.current) return;
    document.querySelector<HTMLElement>(`[data-item="${refocus.current}"]`)?.focus();
    refocus.current = null;
  }, [editingId]);

  const goTo = (next: number) => {
    const target = Math.min(Math.max(1, next), Math.max(1, total));
    if (target === current) return;
    editor.select(null);
    setPage(target);
  };

  // Lo elegido es siempre de la página que se ve: al añadir, quitar o mover páginas, o al deshacerlo,
  // la cinta y el panel no actúan sobre algo que no está a la vista.
  const selectedPage = selected?.page;
  useEffect(() => {
    if (selectedPage !== undefined && selectedPage !== current) useEditor.getState().select(null);
  }, [selectedPage, current]);

  // Cambiar las páginas: `from[i]` es la de antes que pasa a ser la `i + 1` (0 si es nueva).
  const order = slots.map((_, i) => i + 1);
  const relayout = (next: PageSlot[], from: number[], show: number) => {
    editor.setLayout(next, from);
    setPage(show);
  };
  const insertAfter = (slot: PageSlot, from: number) =>
    relayout([...slots.slice(0, current), slot, ...slots.slice(current)], [...order.slice(0, current), from, ...order.slice(current)], current + 1);
  const addBlank = () => insertAfter({ blank: size }, 0);
  const duplicatePage = () => slots[current - 1] && insertAfter(slots[current - 1], current);
  const removePage = () => {
    if (total <= 1) return;
    const keep = order.filter((n) => n !== current);
    relayout(keep.map((n) => slots[n - 1]), keep, Math.min(current, total - 1));
  };
  const movePage = (by: -1 | 1) => {
    const target = current + by;
    if (target < 1 || target > total) return;
    const next = [...order];
    [next[current - 1], next[target - 1]] = [next[target - 1], next[current - 1]];
    relayout(next.map((n) => slots[n - 1]), next, target);
  };

  // Marcar el texto seleccionado en la página: un recuadro por línea.
  const pageSource = sources ? (sources[current - 1] ?? null) : current - 1;
  const pageWords = usePageText(item?.docId, pageSource ?? 0, total > 0 && pageSource !== null);
  const pageMarks = marks.filter((m) => m.page === current);
  const pageEdits = textEdits.filter((e) => e.page === current);
  // Los párrafos de la página, solo mientras se usa «Editar texto».
  const pageBlocksState = usePageBlocks(item?.docId, pageSource ?? 0, tool === "edit_text" && total > 0 && pageSource !== null);
  const markText = (type: TextMark | "redact") => {
    const layer = document.querySelector("[data-text-layer]");
    const rects = layer && pageWords?.status === "ready" ? selectedRects(layer, pageWords.text) : [];
    if (rects.length === 0) {
      useNav
        .getState()
        .setNotice(type === "redact" ? "Selecciona primero el texto que quieres redactar, o marca una zona." : "Selecciona primero el texto que quieres marcar.");
      return;
    }
    const mark: AnnotationMark =
      type === "redact" ? { type, rects } : { type, rects, color: markColor ?? (type === "highlight" ? HIGHLIGHT : MARK_INK) };
    editor.addMark(current, mark);
    window.getSelection()?.removeAllRanges();
  };

  // Redactar: las marcas puestas ahora y las que ya trae el PDF (se miran al abrir «Proteger»).
  const placedRedactions = marks.filter((m) => m.mark.type === "redact");
  const [existingRedactions, setExistingRedactions] = useState<RedactionCount>(NO_REDACTIONS);
  const [confirming, setConfirming] = useState(false);
  const itemPath = item?.path;
  const itemPassword = item?.password ?? null;
  useEffect(() => {
    setExistingRedactions(NO_REDACTIONS);
    if (tab !== "protect" || !itemPath) return;
    let stale = false;
    listAnnotations(itemPath, itemPassword)
      .then((list) => {
        if (stale) return;
        const found = list.filter((a) => a.kind === "redact");
        const pages = [...new Set(found.flatMap((a) => a.pages))].sort((a, b) => a - b);
        setExistingRedactions({ count: found.length, pages });
      })
      // Sin la lista, se aplican las marcadas ahora; las del PDF, si las hay, también (las lee Rust).
      .catch(() => undefined);
    return () => {
      stale = true;
    };
  }, [tab, itemPath, itemPassword]);

  let reason =
    task.fileReason ?? (hasWork({ items, marks, textEdits, layout, watermark, numbers }) ? itemsProblem(items) : "Coloca algún elemento sobre la página.");
  if (reason === null && watermark && watermark.text.trim() === "") reason = "Escribe el texto de la marca de agua.";
  if (!ready) reason = UNAVAILABLE;
  const busy = task.busy || preparing;

  const save = async (folder: string | null) => {
    if (!item || reason !== null || busy) return;
    setPreparing(true);
    try {
      const now = useEditor.getState();
      const built = await buildEditorOperation("edit", now.items, saveSignatureImage);
      const op =
        now.layout || now.watermark || now.numbers || now.marks.length > 0 || now.textEdits.length > 0 ? composed(now, built) : built.op;
      await task.submit(buildDocSpec(op, item, folder, built.images), `Editar · ${fileName(item.path)}`);
    } catch (e) {
      useNav.getState().setNotice(errorText(e, "No se pudo preparar la copia."));
    } finally {
      setPreparing(false);
    }
  };

  let applyReason = task.fileReason ?? itemsProblem(items);
  if (applyReason === null && watermark && watermark.text.trim() === "") applyReason = "Escribe el texto de la marca de agua.";
  if (applyReason === null && placedRedactions.length + existingRedactions.count === 0) applyReason = "Marca primero lo que quieres redactar.";
  if (!ready) applyReason = UNAVAILABLE;

  /** Todo lo pendiente en una copia y, al final, la redacción aplicada: lo marcado se elimina. */
  const applyRedaction = async (keepText: boolean) => {
    setConfirming(false);
    if (!item || applyReason !== null || busy) {
      // Se acaba de confirmar: que no parezca que se aplicó.
      useNav.getState().setNotice(applyReason ?? "No se ha aplicado la redacción: hay otra tarea en marcha. Vuelve a intentarlo cuando termine.");
      return;
    }
    setPreparing(true);
    try {
      const now = useEditor.getState();
      const built = await buildEditorOperation("edit", now.items, saveSignatureImage);
      const areas = now.marks.flatMap(({ page, mark }) => (mark.type === "redact" ? mark.rects.map((at) => ({ page, at })) : []));
      // Las marcas de ahora van como zonas: no hace falta escribirlas antes como anotaciones.
      const rest = { ...now, marks: now.marks.filter((m) => m.mark.type !== "redact") };
      const op = composed(rest, built, { op: "apply_redactions", areas, keep_text: keepText });
      await task.submit(buildDocSpec(op, item, null, built.images), `Redactar · ${fileName(item.path)}`);
    } catch (e) {
      useNav.getState().setNotice(errorText(e, "No se pudo preparar la copia."));
    } finally {
      setPreparing(false);
    }
  };

  const saveIn = async () => {
    try {
      const folder = await pickFolder();
      if (folder) await save(folder);
    } catch {
      useNav.getState().setNotice("No se pudo abrir el selector de carpetas.");
    }
  };

  const paste = () => {
    const held = useEditor.getState().clipboard;
    if (!held || total === 0) return;
    // Lo siguiente que se pegue sale desplazado de esto, no encima.
    useEditor.setState({ clipboard: { element: addCopy(held.element, current, size) } });
  };
  const duplicate = () => {
    if (selected) addCopy(selected.element, selected.page, pages[selected.page - 1] ?? size);
  };
  const cut = () => {
    if (selected && !selected.locked) editor.cut(selected.id);
  };

  // Lo último que se sabe, para el atajo: el oyente no se vuelve a poner en cada cambio.
  const live = useRef({ save, paste, duplicate, cut, selected, goTo, confirming });
  live.current = { save, paste, duplicate, cut, selected, goTo, confirming };
  // Estable: las miniaturas no se vuelven a pintar con cada cambio de lo colocado.
  const onThumb = useCallback((n: number) => live.current.goTo(n), []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      // Con el diálogo de cambios sin aplicar abierto, el teclado es suyo.
      if (useEditor.getState().pending) return;
      const now = live.current;
      // Lo mismo con el de aplicar la redacción: nada cambia ni se guarda por debajo.
      if (now.confirming) return;
      const k = e.key.toLowerCase();
      if (k === "s") {
        e.preventDefault();
        void now.save(null);
        return;
      }
      if (inField(e.target)) return;
      const store = useEditor.getState();
      if (k === "z" && !e.shiftKey) store.undo();
      else if (k === "y" || (k === "z" && e.shiftKey)) store.redo();
      else if (k === "v") now.paste();
      else if (k === "d" && now.selected) now.duplicate();
      else if ((k === "c" || k === "x") && now.selected) {
        // Con texto de la página seleccionado, copiar es copiar ese texto.
        if (window.getSelection()?.toString()) return;
        if (k === "c") store.copy(now.selected.id);
        else now.cut();
      } else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const change = (id: string, geometry: Geometry) => {
    const found = useEditor.getState().items.find((i) => i.id === id);
    // Las geometrías conservan los demás campos del elemento.
    if (found) editor.update(id, { ...found.element, ...geometry } as EditorElement);
  };

  const fileItems: FileMenuItem[] = [
    { label: item ? "Abrir otro PDF…" : "Abrir PDF…", onSelect: () => void choosePdf(item) },
    { label: "Guardar copia", shortcut: "Ctrl+S", disabled: reason !== null || busy, onSelect: () => void save(null) },
    { label: "Guardar copia en…", disabled: reason !== null || busy, onSelect: () => void saveIn() },
    { label: "Cerrar PDF", disabled: !item, onSelect: () => item && guardChange(() => useOrganize.getState().remove("edit", item.id)) },
  ];

  const open = () => {
    const first = task.job?.outputs[0];
    if (first) useNav.getState().go("viewer", () => void useViewer.getState().openPath(first));
  };
  const fail = (e: unknown) => useNav.getState().setNotice(errorText(e, "No se pudo completar la acción."));
  const output = task.job?.outputs[0];

  let center;
  if (!item) {
    center = (
      <div className="flex h-full items-center justify-center p-6">
        <div className="flex max-w-md flex-col items-center gap-3 text-center">
          <p className="font-display text-2xl font-extrabold tracking-[-0.035em]" aria-hidden="true">
            Editar <span className="font-serif font-medium italic text-brand-cream">PDF</span>
          </p>
          <p className="text-sm text-app-muted">
            Añade texto, imágenes, formas y dibujos sobre las páginas de una copia del PDF. El original no se modifica.
          </p>
          <p className="text-sm text-app-muted">Suelta un PDF en la ventana o elígelo.</p>
          <Button variant="primary" onClick={() => void choosePdf(item)}>
            Elegir PDF
          </Button>
          <Warning>{WARNING}</Warning>
        </div>
      </div>
    );
  } else if (item.status === "password") {
    center = <PasswordGate list="edit" items={[item]} />;
  } else if (item.status === "error") {
    center = (
      <div className="flex h-full flex-col items-center justify-center gap-3 p-6">
        <p role="alert" className="flex items-center gap-2 text-sm text-app-danger">
          <CircleAlert size={14} className="shrink-0" aria-hidden="true" />
          {itemStatus(item)}
        </p>
        <Button onClick={() => void choosePdf(item)}>Elegir otro PDF</Button>
      </div>
    );
  } else if (item.status !== "ready" || total === 0) {
    center = (
      <p role="status" className="flex h-full items-center justify-center text-sm text-app-muted">
        Abriendo el PDF…
      </p>
    );
  } else {
    center = (
      <PageEditor
        fill
        zoom={zoom}
        onZoom={setZoom}
        docId={item.docId}
        pages={pages}
        sources={sources}
        overlay={
          watermark || numbers || pageMarks.length > 0 || pageEdits.length > 0
            ? (scale, pageSize) => (
                <PageOverlay
                  marks={pageMarks}
                  textEdits={pageEdits}
                  watermark={watermark}
                  numbers={numbers}
                  page={current}
                  total={total}
                  scale={scale}
                  size={pageSize}
                />
              )
            : undefined
        }
        above={
          tool === "edit_text" && pageBlocksState?.status === "ready"
            ? (scale) => (
                <TextBlocksLayer
                  blocks={pageBlocksState.found.blocks}
                  edits={pageEdits}
                  scale={scale}
                  onText={(block, text) => editor.setTextEdit(current, block, text)}
                />
              )
            : undefined
        }
        page={current}
        onPage={setPage}
        items={items.map((i) =>
          toEditorItem(
            i,
            i.id === writingId
              ? {
                  id: i.id,
                  onText: (value) => {
                    const found = useEditor.getState().items.find((it) => it.id === i.id);
                    if (found?.element.type === "text") editor.update(i.id, retyped(found.element, value));
                  },
                  onEnd: stopWriting,
                }
              : undefined,
          ),
        )}
        selectedId={selectedId}
        onSelect={editor.select}
        tool={TOOLS.find((t) => t.value === tool)?.draw ?? "select"}
        onCreate={(geometry, how) => {
          if (tool === "redact_zone") {
            setTool("select");
            if ("at" in geometry) editor.addMark(current, { type: "redact", rects: [newBox(geometry.at, how, [150, 20], size)] });
            return undefined;
          }
          const id = addElement(tool, current, size, geometry, how, nextFont);
          // Dibujar a mano alzada suele ser de varios trazos.
          if (id && tool !== "ink") setTool("select");
          // Un texto nuevo se escribe ya, en su sitio.
          if (id && (tool === "text" || tool === "cover")) setEditingId(id);
          return id;
        }}
        onChange={change}
        onDelete={editor.remove}
        onGestureStart={editor.beginGesture}
        onGestureEnd={editor.endGesture}
        onActivate={write}
      />
    );
  }

  const none = !selected;
  const fixed = !selected || Boolean(selected.locked);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <h1 className="sr-only">Editar PDF</h1>
      {confirming && (
        <ApplyRedactionDialog
          placed={{ count: placedRedactions.length, pages: [...new Set(placedRedactions.map((m) => m.page))].sort((a, b) => a - b) }}
          existing={existingRedactions}
          onCancel={() => setConfirming(false)}
          onApply={(keepText) => void applyRedaction(keepText)}
        />
      )}
      <RibbonTabs tabs={TABS} active={tab} onSelect={setTab} panelId={panelId}>
        <FileMenu items={fileItems} />
      </RibbonTabs>
      <div
        id={panelId}
        role="tabpanel"
        data-tour="edit-ribbon"
        aria-label={TABS.find((t) => t.id === tab)?.label}
        className="border-b border-app-line bg-app-panel"
      >
        <div
          role="toolbar"
          aria-label="Herramientas de edición"
          onKeyDown={ribbonKey}
          className="scroll-thin flex items-stretch overflow-x-auto px-1 py-1.5"
        >
          <RibbonGroup label="Historial">
            <RibbonButton icon={Undo2} label="Deshacer" shortcut="Ctrl+Z" disabled={!canUndo} onClick={editor.undo} />
            <RibbonButton icon={Redo2} label="Rehacer" shortcut="Ctrl+Y" disabled={!canRedo} onClick={editor.redo} />
          </RibbonGroup>
          {tab === "home" && (
            <>
              <RibbonGroup label="Páginas">
                <RibbonButton icon={ChevronLeft} label="Página anterior" disabled={current <= 1} onClick={() => goTo(current - 1)} />
                <span className="min-w-12 text-center text-xs tabular-nums text-app-text" aria-live="polite">
                  {total > 0 ? `${current} / ${total}` : "—"}
                </span>
                <RibbonButton icon={ChevronRight} label="Página siguiente" disabled={current >= total} onClick={() => goTo(current + 1)} />
              </RibbonGroup>
              <RibbonGroup label="Portapapeles">
                <RibbonButton icon={Copy} label="Copiar" shortcut="Ctrl+C" disabled={none} onClick={() => selected && editor.copy(selected.id)} />
                <RibbonButton icon={Scissors} label="Cortar" shortcut="Ctrl+X" disabled={fixed} onClick={cut} />
                <RibbonButton icon={ClipboardPaste} label="Pegar" shortcut="Ctrl+V" disabled={!clipboard || total === 0} onClick={paste} />
                <RibbonButton icon={CopyPlus} label="Duplicar" shortcut="Ctrl+D" disabled={none} onClick={duplicate} />
              </RibbonGroup>
              <RibbonGroup label="Fuente">
                <select
                  aria-label="Familia de letra"
                  title="Familia de letra"
                  className={FONT_FIELD + " w-24"}
                  disabled={chosenText?.locked}
                  value={font.family}
                  onChange={(e) => setFont({ family: e.target.value as Family })}
                >
                  {FAMILIES.map((f) => (
                    <option key={f.value} value={f.value}>
                      {f.label}
                    </option>
                  ))}
                </select>
                <input
                  type="number"
                  aria-label="Tamaño de letra"
                  title="Tamaño de letra, en puntos"
                  className={FONT_FIELD + " w-14 tabular-nums"}
                  disabled={chosenText?.locked}
                  min={1}
                  max={LIMITS.fontSize}
                  value={font.size}
                  onChange={(e) => {
                    const size = Number(e.target.value);
                    if (Number.isFinite(size) && size >= 1 && size <= LIMITS.fontSize) setFont({ size });
                  }}
                />
                <RibbonButton icon={Bold} label="Negrita" pressed={font.bold} disabled={chosenText?.locked} onClick={() => setFont({ bold: !font.bold })} />
                <RibbonButton icon={Italic} label="Cursiva" pressed={font.italic} disabled={chosenText?.locked} onClick={() => setFont({ italic: !font.italic })} />
                <RibbonButton
                  icon={Underline}
                  label="Subrayado"
                  pressed={font.underline}
                  disabled={chosenText?.locked}
                  onClick={() => setFont({ underline: !font.underline })}
                />
                {ALIGNS.map((a) => (
                  <RibbonButton
                    key={a.value}
                    icon={a.icon}
                    label={a.label}
                    pressed={font.align === a.value}
                    disabled={chosenText?.locked}
                    onClick={() => setFont({ align: a.value })}
                  />
                ))}
                <input
                  type="color"
                  aria-label="Color del texto"
                  title="Color del texto"
                  className="h-7 w-7 cursor-pointer rounded border border-app-line bg-app-card p-0.5 disabled:pointer-events-none disabled:opacity-40"
                  disabled={chosenText?.locked}
                  value={font.color}
                  onChange={(e) => setFont({ color: e.target.value })}
                />
              </RibbonGroup>
              <RibbonGroup label="Organizar">
                <RibbonButton icon={ArrowUpToLine} label="Traer al frente" disabled={none} onClick={() => selected && editor.toFront(selected.id)} />
                <RibbonButton icon={ArrowDownToLine} label="Enviar al fondo" disabled={none} onClick={() => selected && editor.toBack(selected.id)} />
                <RibbonButton
                  icon={selected?.locked ? Lock : LockOpen}
                  label="Bloquear"
                  pressed={Boolean(selected?.locked)}
                  disabled={none}
                  onClick={() => selected && editor.setLocked(selected.id, !selected.locked)}
                />
                <RibbonButton icon={Trash2} label="Borrar" shortcut="Supr" disabled={fixed} onClick={() => selected && editor.remove(selected.id)} />
              </RibbonGroup>
            </>
          )}
          {tab === "insert" &&
            TOOL_GROUPS.map((group) => (
              <RibbonGroup key={group.label} label={group.label}>
                {group.tools.map((t) => (
                  <RibbonButton
                    key={t.value}
                    icon={t.icon}
                    label={t.label}
                    text={group.tools.length === 1}
                    pressed={tool === t.value}
                    // «Editar texto» se deja como se coge.
                    onClick={() => setTool(t.value === "edit_text" && tool === "edit_text" ? "select" : t.value)}
                  />
                ))}
              </RibbonGroup>
            ))}
          {tab === "insert" && (
            <RibbonGroup label="Marcar texto">
              {MARKS.map((m) => (
                <RibbonButton key={m.value} icon={m.icon} label={m.label} disabled={total === 0} onClick={() => markText(m.value)} />
              ))}
              <input
                type="color"
                aria-label="Color del marcado"
                title="Color del marcado"
                className="h-7 w-7 cursor-pointer rounded border border-app-line bg-app-card p-0.5"
                value={markColor ?? HIGHLIGHT}
                onChange={(e) => setMarkColor(e.target.value)}
              />
              <RibbonButton
                icon={RemoveFormatting}
                label="Quitar marcas de la página"
                disabled={!pageMarks.some((m) => m.mark.type !== "redact")}
                onClick={() => editor.clearMarks(current)}
              />
            </RibbonGroup>
          )}
          {tab === "page" && (
            <RibbonGroup label="Todas las páginas">
              <RibbonButton icon={Droplets} label="Marca de agua" text pressed={Boolean(watermark)} disabled={total === 0} onClick={() => openPanel("watermark")} />
              <RibbonButton icon={Hash} label="Números de página" text pressed={Boolean(numbers)} disabled={total === 0} onClick={() => openPanel("numbers")} />
            </RibbonGroup>
          )}
          {tab === "protect" && (
            <RibbonGroup label="Redactar">
              <RibbonButton icon={BLACKOUT.icon} label={BLACKOUT.label} text pressed={tool === "blackout"} onClick={() => setTool("blackout")} />
              <RibbonButton icon={TextSelect} label="Marcar para redactar" text disabled={total === 0} onClick={() => markText("redact")} />
              <RibbonButton icon={REDACT_ZONE.icon} label={REDACT_ZONE.label} text pressed={tool === "redact_zone"} onClick={() => setTool("redact_zone")} />
              <RibbonButton
                icon={RemoveFormatting}
                label="Quitar marcas de redacción de la página"
                disabled={!placedRedactions.some((m) => m.page === current)}
                onClick={() => editor.clearMarks(current, true)}
              />
              <RibbonButton
                icon={ShieldCheck}
                label="Aplicar redacción"
                text
                disabled={applyReason !== null || busy}
                onClick={() => setConfirming(true)}
              />
            </RibbonGroup>
          )}
          {tab === "view" && (
            <RibbonGroup label="Paneles">
              <RibbonButton icon={PanelLeft} label="Miniaturas" text pressed={thumbs} onClick={() => setThumbs((v) => !v)} />
              <RibbonButton icon={PanelRight} label="Propiedades" text pressed={props} onClick={() => setProps((v) => !v)} />
            </RibbonGroup>
          )}
          <div className="flex-1" />
          <RibbonGroup label="Vista">
            <RibbonButton icon={Minus} label="Reducir zoom" onClick={() => setZoom(stepZoom(zoom, -1))} />
            <span className="w-12 text-center text-xs tabular-nums text-app-text" aria-live="polite">
              {zoom === "fit" ? "Ajuste" : `${Math.round(zoom * 100)} %`}
            </span>
            <RibbonButton icon={Plus} label="Aumentar zoom" onClick={() => setZoom(stepZoom(zoom, 1))} />
            <RibbonButton icon={Maximize} label="Ajustar a la ventana" pressed={zoom === "fit"} onClick={() => setZoom("fit")} />
          </RibbonGroup>
          <div className="flex shrink-0 items-center px-2.5">
            <RibbonButton icon={Save} label="Guardar copia" shortcut="Ctrl+S" text primary disabled={reason !== null || busy} onClick={() => void save(null)} />
          </div>
        </div>
      </div>
      {tool === "edit_text" && total > 0 && (
        <p role="status" className="border-b border-app-line bg-app-panel px-4 py-1.5 text-xs text-app-muted">
          {editTextHelp(
            pageSource === null ? "blank" : pageBlocksState,
            pageEdits.some((e) => e.block.mixed),
          )}
        </p>
      )}
      {tab === "protect" && (
        <p className="border-b border-app-line bg-app-panel px-4 py-1.5 text-xs text-app-muted">
          Tapar con una figura no borra nada: el texto sigue debajo y se puede copiar. Una marca de redacción lo tapa, pero sigue en el
          archivo hasta que se aplica. Aplicar la redacción lo elimina para siempre de la copia.
        </p>
      )}

      <div className="flex min-h-0 flex-1">
        {thumbs && total > 0 && item && (
          <aside data-tour="edit-pages" className="flex w-44 shrink-0 flex-col border-r border-app-line bg-app-panel">
            <Thumbnails docId={item.docId} pages={pages} sources={sources} page={current} onPage={onThumb} />
            <div role="toolbar" aria-label="Páginas de la copia" className="flex flex-wrap items-center justify-center gap-1 border-t border-app-line p-1.5">
              <PageAction label="Añadir página en blanco" text="Añadir" onClick={addBlank} />
              <PageAction label="Duplicar página" text="Duplicar" onClick={duplicatePage} />
              <PageAction label="Quitar página" text="Quitar" disabled={total <= 1} onClick={removePage} />
              <RibbonButton icon={ArrowUp} label="Subir página" disabled={current <= 1} onClick={() => movePage(-1)} />
              <RibbonButton icon={ArrowDown} label="Bajar página" disabled={current >= total} onClick={() => movePage(1)} />
            </div>
            <p className="truncate border-t border-app-line px-3 py-1.5 text-[10px] text-app-muted" title={item.path}>
              {fileName(item.path)}
            </p>
          </aside>
        )}
        <div data-tour="edit-center" className="min-h-0 min-w-0 flex-1 bg-app-bg">{center}</div>
        {props && (
          <aside aria-label="Propiedades" data-tour="edit-props" className="scroll-thin flex w-72 shrink-0 flex-col gap-4 overflow-y-auto border-l border-app-line bg-app-panel p-3">
            {tool === "image" && (
              <section>
                <h2 className="mb-3 text-[11px] font-bold uppercase tracking-[0.14em] text-brand-cream-lo">Imagen</h2>
                <ImagePicker stamp={stamp} />
              </section>
            )}
            {panel === "watermark" && watermark && (
              <section>
                <h2 className="mb-3 text-[11px] font-bold uppercase tracking-[0.14em] text-brand-cream-lo">Marca de agua</h2>
                <WatermarkPanel value={watermark} onChange={editor.setWatermark} onRemove={() => editor.setWatermark(null)} />
              </section>
            )}
            {panel === "numbers" && numbers && (
              <section>
                <h2 className="mb-3 text-[11px] font-bold uppercase tracking-[0.14em] text-brand-cream-lo">Números de página</h2>
                <NumbersPanel value={numbers} onChange={editor.setNumbers} onRemove={() => editor.setNumbers(null)} />
              </section>
            )}
            <section className={panel === "element" ? "" : "hidden"}>
              <h2 className="mb-3 text-[11px] font-bold uppercase tracking-[0.14em] text-brand-cream-lo">Elemento</h2>
              {selected && selected.locked && (
                <div className="flex flex-col items-start gap-3">
                  <p className="text-sm text-app-muted">Este elemento está bloqueado: no se mueve ni se borra.</p>
                  <Button onClick={() => editor.setLocked(selected.id, false)}>Desbloquear</Button>
                </div>
              )}
              {selected && !selected.locked && pages[selected.page - 1] && (
                <ElementFields key={selected.id} item={selected} page={pages[selected.page - 1]} textRef={textRef} />
              )}
              {!selected && (
                <div className="flex flex-col gap-3">
                  <p className="text-sm text-app-muted">
                    {items.length === 0
                      ? "Elige una herramienta en Insertar y haz clic o arrastra sobre la página."
                      : `Elementos colocados: ${items.length}. Elige uno sobre la página para cambiarlo.`}
                  </p>
                  {item && <Warning>{WARNING}</Warning>}
                </div>
              )}
            </section>
          </aside>
        )}
      </div>

      <footer data-tour="edit-status" className="flex min-h-9 flex-wrap items-center gap-x-4 gap-y-1 border-t border-app-line bg-app-panel px-3 py-1.5 text-xs">
        {(state === "en-cola" || state === "en-curso") && task.job && (
          <p role="status" className="flex items-center gap-2 text-app-text">
            <Loader2 size={14} className="shrink-0 animate-spin text-brand-cream-lo" aria-hidden="true" />
            Guardando la copia… <span className="tabular-nums">{Math.round(task.job.fraction * 100)} %</span>
          </p>
        )}
        {state === "hecho" && output && (
          <>
            <p role="status" className="flex min-w-0 items-center gap-2 text-app-text">
              <CheckCircle2 size={14} className="shrink-0 text-brand-cream" aria-hidden="true" />
              <span className="truncate" title={output}>
                Listo · {fileName(output)}
              </span>
            </p>
            <Button size="sm" onClick={open}>
              Abrir
            </Button>
            <Button size="sm" onClick={() => revealInFolder(output).catch(fail)}>
              Mostrar en carpeta
            </Button>
            {task.job?.notices.map((n) => (
              <p key={n} role="status" className="w-full break-words text-brand-cream-lo">
                {n}
              </p>
            ))}
          </>
        )}
        {state === "error" && task.job && (
          <p role="alert" className="flex items-start gap-2 break-words text-app-danger">
            <CircleAlert size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
            {task.job.error ? errorText(task.job.error, "No se pudo guardar la copia.") : "No se pudo guardar la copia."}
          </p>
        )}
        {state === "cancelado" && <p className="text-app-muted">Tarea cancelada.</p>}
        {!task.job && (
          <p className="text-app-muted">
            {reason ??
              (dirty
                ? unsavedText(items.length + marks.length, layout !== null, Boolean(watermark), Boolean(numbers), textEdits.length)
                : "Todo está guardado en la copia.")}
          </p>
        )}
      </footer>
    </div>
  );
}

export function EditScreen() {
  const list = useOrganizeList("edit");
  const item = list[0];
  // De qué PDF es lo que se ve. Ajuste durante el render: solo se remonta al dejar uno.
  const [owner, setOwner] = useState({ id: item?.id, key: 0 });
  if (owner.id !== item?.id) setOwner({ id: item?.id, key: owner.id === undefined ? owner.key : owner.key + 1 });
  return (
    <>
      <EditorGuard />
      <Workspace key={owner.key} item={item} />
    </>
  );
}
