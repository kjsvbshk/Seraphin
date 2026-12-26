import {
  ArrowDown,
  ArrowDownToLine,
  ArrowUp,
  ArrowUpToLine,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  CircleAlert,
  ClipboardPaste,
  Copy,
  CopyPlus,
  Droplets,
  Hash,
  Loader2,
  Lock,
  LockOpen,
  Maximize,
  Minus,
  PanelLeft,
  PanelRight,
  Plus,
  Redo2,
  Save,
  Scissors,
  Trash2,
  Undo2,
} from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { listAnnotations, revealInFolder, saveSignatureImage } from "../../ipc/client";
import { pickFolder, pickPdfs } from "../../ipc/native";
import { type AnnotationMark, type PageSize } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { engineReady, useCapabilities } from "../capabilities/store";
import { buildDocSpec } from "../docops/operation";
import { useDocTask } from "../docops/parts";
import { fileName, useNav } from "../home/nav";
import { errorText } from "../ocr/store";
import { addPdfs, itemStatus, PasswordGate } from "../organize/parts";
import { useOrganize, type PdfItem } from "../organize/store";
import { useSession } from "../session/store";
import { selectedRects } from "../text/selection";
import { usePageText } from "../text/usePageText";
import { showInViewer } from "../viewer/openFiles";
import { pathKey, type Zoom } from "../viewer/store";
import { stepZoom } from "../viewer/Toolbar";
import { DEFAULT_FONT, fontOf, withFont, type Font } from "./font";
import { type Geometry } from "./geometry";
import { buildEditorOperation, itemsProblem } from "./operation";
import { PageEditor } from "./PageEditor";
import { guardChange, Warning } from "./parts";
import { newBox } from "./placing";
import { hasWork, isDirty, useEditor, type EditorElement, type PageSlot } from "./store";
import { DEFAULT_NUMBERS, DEFAULT_WATERMARK, PageOverlay } from "./workspace/PagePanels";
import { ApplyRedactionDialog, type RedactionCount } from "./workspace/ApplyRedaction";
import { TextBlocksLayer, usePageBlocks } from "./workspace/TextBlocks";
import { FileMenu, RibbonButton, RibbonGroup, RibbonTabs, type FileMenuItem } from "./workspace/Ribbon";
import { Thumbnails } from "./workspace/Thumbnails";
import {
  type Tool,
  TOOL_GROUPS,
  TOOLS,
  TABS,
  type TextMark,
  HIGHLIGHT,
  MARK_INK,
} from "./tools/catalog";
import { UNAVAILABLE, WARNING, editTextHelp, unsavedText } from "./tools/labels";
import { addElement } from "./elements/factory";
import { addCopy } from "./elements/clipboard";
import { retyped } from "./text/InlineText";
import { toEditorItem } from "./elements/toEditorItem";
import { PropertiesPanel } from "./properties/PropertiesPanel";
import { RedactionGroup } from "./tools/redaction/RedactionGroup";
import { MarkGroup } from "./tools/marks/MarkGroup";
import { buildCompose } from "./composition/buildCompose";
import { PageAction } from "./workspace/PageAction";
import { ribbonKey, useEditorShortcuts } from "./hooks/useEditorShortcuts";
import { FinishGroup } from "./tools/FinishGroup";
import { FontGroup } from "./tools/text/FontGroup";

const NO_REDACTIONS: RedactionCount = { count: 0, pages: [] };


/** Abre el selector y cambia de PDF; cancelar o elegir el mismo no cambia (ni pierde) nada. */
async function choosePdf(item: PdfItem | undefined): Promise<void> {
  try {
    const [path] = await pickPdfs(false);
    if (path && !(item && pathKey(path) === pathKey(item.path))) guardChange(() => addPdfs("edit", [path]));
  } catch {
    useNav.getState().setNotice("No se pudo abrir el selector de archivos.");
  }
}

export function EditorWorkspace({ item }: { item: PdfItem | undefined }) {
  const inSession = item?.path.startsWith("sp-session://");
  const panelId = useId();
  // Cada revisión de la sesión remonta el editor: se sigue donde se estaba.
  const [kept] = useState(() => (inSession ? useSession.getState().view : null));
  const [page, setPage] = useState(kept?.page ?? 1);
  const [tool, setTool] = useState<Tool>("select");
  const [tab, setTab] = useState(kept?.tab ?? "home");
  const [zoom, setZoom] = useState<Zoom>(kept?.zoom ?? "fit");
  const [thumbs, setThumbs] = useState(kept?.thumbs ?? true);
  const [props, setProps] = useState(kept?.props ?? true);
  useEffect(() => {
    if (inSession) useSession.setState({ view: { page, zoom, tab, thumbs, props } });
  }, [inSession, page, zoom, tab, thumbs, props]);
  /** Qué enseña el panel de la derecha. */
  const [side, setSide] = useState<"element" | "watermark" | "numbers">("element");
  const marks = useEditor((s) => s.marks);
  const textEdits = useEditor((s) => s.textEdits);
  /** El color del marcado, si se ha elegido uno; si no, amarillo al destacar y rojo en lo demás. */
  const [markColor, setMarkColor] = useState<string | null>(null);
  const watermark = useEditor((s) => s.watermark);
  const compression = useEditor((s) => s.compression);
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
  // En la sesión, redactar exporta una copia aparte: aquí lo pendiente sigue sin aplicar.
  const exporting = useRef(false);
  useEffect(() => {
    if (state === "hecho" && !(inSession && exporting.current)) useEditor.getState().markApplied(useEditor.getState().revision);
  }, [state, inSession]);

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
    task.fileReason ?? (hasWork({ items, marks, textEdits, layout, watermark, numbers, compression }) ? itemsProblem(items) : "Coloca algún elemento sobre la página.");
  if (reason === null && watermark && watermark.text.trim() === "") reason = "Escribe el texto de la marca de agua.";
  if (!ready) reason = UNAVAILABLE;
  const busy = task.busy || preparing;

  const save = async (folder: string | null) => {
    if (!item || reason !== null || busy) return;
    exporting.current = false;
    setPreparing(true);
    try {
      const now = useEditor.getState();
      const built = await buildEditorOperation("edit", now.items, saveSignatureImage);
      const op =
        now.layout || now.watermark || now.numbers || now.compression || now.marks.length > 0 || now.textEdits.length > 0 ? buildCompose(now, built) : built.op;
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
  if (compression) applyReason = "Elige «Sin comprimir» en Finalizar antes de aplicar la redacción.";
  if (!ready) applyReason = UNAVAILABLE;

  /** Todo lo pendiente en una copia y, al final, la redacción aplicada: lo marcado se elimina. */
  const applyRedaction = async (keepText: boolean) => {
    setConfirming(false);
    if (!item || applyReason !== null || busy) {
      // Se acaba de confirmar: que no parezca que se aplicó.
      useNav.getState().setNotice(applyReason ?? "No se ha aplicado la redacción: hay otra tarea en marcha. Vuelve a intentarlo cuando termine.");
      return;
    }
    exporting.current = true;
    setPreparing(true);
    try {
      const now = useEditor.getState();
      const built = await buildEditorOperation("edit", now.items, saveSignatureImage);
      const areas = now.marks.flatMap(({ page, mark }) => (mark.type === "redact" ? mark.rects.map((at) => ({ page, at })) : []));
      // Las marcas de ahora van como zonas: no hace falta escribirlas antes como anotaciones.
      const rest = { ...now, marks: now.marks.filter((m) => m.mark.type !== "redact") };
      const op = buildCompose(rest, built, { op: "apply_redactions", areas, keep_text: keepText });
      await task.submit(buildDocSpec(op, item, null, built.images), `Redactar · ${fileName(item.path)}`);
    } catch (e) {
      useNav.getState().setNotice(errorText(e, "No se pudo preparar la copia."));
    } finally {
      setPreparing(false);
    }
  };

  const saveIn = async () => {
    const base = useEditor.getState().revision;
    try {
      const folder = await pickFolder();
      if (!folder) return;
      if (useEditor.getState().revision !== base || useOrganize.getState().lists.edit[0]?.id !== item?.id) {
        useNav.getState().setNotice("El documento cambió. Revisa la copia antes de volver a guardar.");
        return;
      }
      await save(folder);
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

  const onThumb = useEditorShortcuts({ save, paste, duplicate, cut, selected, goTo, confirming });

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
    if (first) showInViewer([first]);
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
        {!inSession && <Button onClick={() => void choosePdf(item)}>Elegir otro PDF</Button>}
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
        {!inSession && <FileMenu items={fileItems} />}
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
              <FontGroup font={font} setFont={setFont} locked={chosenText?.locked} />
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
            <MarkGroup current={current} total={total} markText={markText} markColor={markColor} setMarkColor={setMarkColor} />
          )}
          {tab === "page" && (
            <RibbonGroup label="Todas las páginas">
              <RibbonButton icon={Droplets} label="Marca de agua" text pressed={Boolean(watermark)} disabled={total === 0} onClick={() => openPanel("watermark")} />
              <RibbonButton icon={Hash} label="Números de página" text pressed={Boolean(numbers)} disabled={total === 0} onClick={() => openPanel("numbers")} />
            </RibbonGroup>
          )}
          {tab === "protect" && (
            <RedactionGroup
              tool={tool}
              setTool={setTool}
              current={current}
              total={total}
              markText={markText}
              canApply={applyReason === null && !busy}
              onConfirm={() => setConfirming(true)}
            />
          )}
          {tab === "finish" && (
            <FinishGroup disabled={total === 0 || busy} canSave={reason === null && !busy} session={inSession} saveIn={saveIn} />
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
            <RibbonButton icon={Save} label={inSession ? "Aplicar cambios" : "Guardar copia"} shortcut="Ctrl+S" text primary disabled={reason !== null || busy} onClick={() => void save(null)} />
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
      {tab === "finish" && (
        <p className="border-b border-app-line bg-app-panel px-4 py-2 text-sm text-app-muted">
          {inSession ? "Aplica la compresión a la sesión y pulsa Finalizar para elegir la carpeta de destino."
            : "«Guardar copia» crea un PDF junto al original. Puedes elegir otra carpeta o seguir editando."}
          {compression && " La compresión se aplica al final y puede reducir la calidad de las imágenes."}
        </p>
      )}
      {tab === "protect" && (
        <p className="border-b border-app-line bg-app-panel px-4 py-1.5 text-xs text-app-muted">
          {compression && <strong>Elige «Sin comprimir» en Finalizar para aplicar la redacción. </strong>}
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
            <p className="truncate border-t border-app-line px-3 py-1.5 text-xs text-app-muted" title={item.path}>
              {fileName(item.path)}
            </p>
          </aside>
        )}
        <div data-tour="edit-center" className="min-h-0 min-w-0 flex-1 bg-app-bg">{center}</div>
        {props && (
          <PropertiesPanel
            image={tool === "image"}
            panel={panel}
            selected={selected}
            pages={pages}
            hasDocument={Boolean(item)}
            textRef={textRef}
          />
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
        {state === "error" && compression && (
          <button className="text-brand-cream underline" onClick={() => editor.setCompression(null)}>
            Quitar compresión y conservar los cambios
          </button>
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
                ? unsavedText(items.length + marks.length, layout !== null, Boolean(watermark), Boolean(numbers), textEdits.length, compression)
                : "Todo está guardado en la copia.")}
          </p>
        )}
      </footer>
    </div>
  );
}
