/**
 * Anotar: resaltar, subrayar y tachar texto, dibujar formas y dejar notas, todo como anotaciones
 * PDF de verdad; y quitar las que ya tiene el PDF. Rust las crea y las quita: aquí solo se
 * describe dónde. Lo que no se ha aplicado pide confirmación antes de perderse.
 */

import { useEffect, useId, useRef, useState } from "react";
import { listAnnotations, pageTextRects } from "../../ipc/client";
import type { ExistingAnnotation, PageSize } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { inputCls } from "../../ui/Field";
import { FOCUS_RING } from "../../ui/focus";
import { buildDocSpec } from "../docops/operation";
import { DocActions, DocScreen, useDocTask } from "../docops/parts";
import { useNav } from "../home/nav";
import { errorText } from "../ocr/store";
import type { PdfItem } from "../organize/store";
import {
  annotateProblem,
  buildAnnotateOperation,
  geometryOf,
  isMarkup,
  MAX_ADD,
  NOTE_SIZE,
  snap,
  withGeometry,
  type Draft,
  type LinesByPage,
} from "./annotate";
import { ColorField } from "./fields";
import type { Geometry } from "./geometry";
import { LIMITS } from "./operation";
import { type Creation, type DrawTool, type EditorItem } from "./PageEditor";
import { PanelNotes, WorkspacePage, WorkspaceRibbon } from "../workspace/Workspace";
import { EditorGuard, GeometryFields, guardChange, NumberField, Warning } from "./parts";
import { newBox, newLine } from "./placing";
import { useEditor } from "./store";
import { ElementVisual } from "./visuals";

type Tool = "select" | Draft["type"];

const TOOLS: { value: Tool; label: string; draw: DrawTool }[] = [
  { value: "select", label: "Seleccionar", draw: "select" },
  { value: "highlight", label: "Resaltar", draw: "box" },
  { value: "underline", label: "Subrayar", draw: "box" },
  { value: "strikeout", label: "Tachar", draw: "box" },
  { value: "square", label: "Rectángulo", draw: "box" },
  { value: "circle", label: "Elipse", draw: "box" },
  { value: "line", label: "Línea", draw: "line" },
  { value: "arrow", label: "Flecha", draw: "line" },
  { value: "ink", label: "Mano alzada", draw: "ink" },
  { value: "note", label: "Nota", draw: "box" },
];

/** Cómo se llama cada anotación nueva sobre la página (lector de pantalla). */
const LABEL: Record<Draft["type"], string> = {
  highlight: "Resaltado",
  underline: "Subrayado",
  strikeout: "Tachado",
  square: "Rectángulo",
  circle: "Elipse",
  line: "Línea",
  arrow: "Flecha",
  ink: "Trazo",
  note: "Nota",
};

/** Las que ya tiene el PDF, con su artículo. */
const EXISTING_NAME: Record<ExistingAnnotation["kind"], string> = {
  highlight: "el resaltado",
  underline: "el subrayado",
  strikeout: "el tachado",
  squiggly: "el subrayado ondulado",
  redact: "la marca de redacción",
  square: "el rectángulo",
  circle: "la elipse",
  line: "la línea",
  ink: "el trazo",
  note: "la nota",
};

/** Colores de partida de lo que se pone en el documento (no son colores de la interfaz). */
const HIGHLIGHT = "#ffd400";
const INK = "#d11a2a";
const STROKE = 2;
const WHAT = "anotado o marcado para quitar";

let counter = 0;

type Loaded = { status: "loading" } | { status: "error"; message: string } | { status: "ready"; list: ExistingAnnotation[] };

/** Las anotaciones que ya tiene el PDF. */
function useExisting(item: PdfItem | undefined): Loaded {
  const path = item?.status === "ready" ? item.path : undefined;
  const password = item?.password;
  const [loaded, setLoaded] = useState<Loaded>({ status: "loading" });
  useEffect(() => {
    if (!path) return;
    let stale = false;
    listAnnotations(path, password ?? null).then(
      (list) => {
        if (!stale) setLoaded({ status: "ready", list });
      },
      (e: unknown) => {
        if (!stale) setLoaded({ status: "error", message: errorText(e, "No se pudieron leer las anotaciones.") });
      },
    );
    return () => {
      stale = true;
    };
  }, [path, password]);
  return loaded;
}

/**
 * Dónde está el texto de las páginas que lo necesitan; cada una se pide una sola vez, salvo que
 * falle y se pida otra vez (`retry`).
 */
function useLines(item: PdfItem | undefined, needed: number[]): { lines: LinesByPage; retry: () => void } {
  const path = item?.status === "ready" ? item.path : undefined;
  const password = item?.password;
  const [lines, setLines] = useState<LinesByPage>({});
  const [attempt, setAttempt] = useState(0);
  const asked = useRef(new Set<number>());
  const wanted = [...new Set(needed)].sort((a, b) => a - b).join(",");
  useEffect(() => {
    if (!path || !wanted) return;
    for (const page of wanted.split(",").map(Number)) {
      if (asked.current.has(page)) continue;
      asked.current.add(page);
      setLines((all) => ({ ...all, [page]: "loading" }));
      pageTextRects(path, page, password ?? null).then(
        (found) => setLines((all) => ({ ...all, [page]: found })),
        () => setLines((all) => ({ ...all, [page]: "error" })),
      );
    }
  }, [path, password, wanted, attempt]);
  const retry = () => {
    const failed = Object.keys(lines).filter((p) => lines[Number(p)] === "error");
    for (const p of failed) asked.current.delete(Number(p));
    setLines((all) => Object.fromEntries(Object.entries(all).filter(([, l]) => l !== "error")));
    setAttempt((n) => n + 1);
  };
  return { lines, retry };
}

/** «de la página 2» o «de las páginas 1 y 3». */
function onPages(pages: number[]): string {
  if (pages.length <= 1) return `de la página ${pages[0]}`;
  return `de las páginas ${pages.slice(0, -1).join(", ")} y ${pages[pages.length - 1]}`;
}

/** Cómo se verá, aproximadamente: la posición final la calcula Rust. */
function DraftVisual({ draft, lines, scale }: { draft: Draft; lines: LinesByPage; scale: number }) {
  switch (draft.type) {
    case "highlight":
    case "underline":
    case "strikeout": {
      const found = lines[draft.page];
      const rects = snap(draft.zone, Array.isArray(found) ? found : undefined);
      return (
        <>
          {rects.map((r, i) => {
            const thick = Math.max(1, r.h * 0.08 * scale);
            const top = draft.type === "underline" ? r.h * scale - thick : draft.type === "strikeout" ? (r.h * scale - thick) / 2 : 0;
            return (
              <span
                key={i}
                className="absolute block"
                style={{
                  left: (r.x - draft.zone.x) * scale,
                  top: (r.y - draft.zone.y) * scale + top,
                  width: r.w * scale,
                  height: draft.type === "highlight" ? r.h * scale : thick,
                  background: draft.color,
                  opacity: draft.type === "highlight" ? 0.45 : 1,
                  mixBlendMode: "multiply",
                }}
              />
            );
          })}
        </>
      );
    }
    case "square":
    case "circle":
      return (
        <ElementVisual
          element={{ type: draft.type === "square" ? "rect" : "ellipse", at: draft.at, stroke: draft.color, fill: null, width: draft.width }}
          scale={scale}
        />
      );
    case "line":
    case "arrow":
      return (
        <ElementVisual
          element={{ type: "line", from: draft.from, to: draft.to, color: draft.color, width: draft.width, arrow: draft.type === "arrow" }}
          scale={scale}
        />
      );
    case "ink":
      return <ElementVisual element={{ type: "ink", points: draft.points, color: draft.color, width: draft.width }} scale={scale} />;
    case "note":
      return <span className="block h-full w-full rounded-sm border border-app-text/70" style={{ background: draft.color }} />;
  }
}

/** La anotación nueva que crea `tool` con esa geometría. */
function newDraft(tool: Draft["type"], page: number, size: PageSize, g: Geometry, how: Creation): Draft | undefined {
  const id = `an-${++counter}`;
  if ("points" in g) return tool === "ink" ? { id, page, type: "ink", points: g.points, color: INK, width: STROKE } : undefined;
  if ("from" in g) {
    if (tool !== "line" && tool !== "arrow") return undefined;
    return { id, page, type: tool, ...newLine(g, how, size), color: INK, width: STROKE };
  }
  switch (tool) {
    case "highlight":
      return { id, page, type: tool, zone: newBox(g.at, how, [200, 20], size), color: HIGHLIGHT };
    case "underline":
    case "strikeout":
      return { id, page, type: tool, zone: newBox(g.at, how, [200, 20], size), color: INK };
    case "square":
    case "circle":
      return { id, page, type: tool, at: newBox(g.at, how, [150, 60], size), color: INK, width: STROKE };
    case "note": {
      // Siempre del tamaño del icono, donde se hizo clic o en el centro.
      const at = newBox(g.at, { click: true, centered: how.centered }, [NOTE_SIZE, NOTE_SIZE], size);
      return { id, page, type: "note", at: [at.x, at.y], text: "", color: HIGHLIGHT };
    }
    default:
      return undefined;
  }
}

function DraftFields({
  draft,
  page,
  noteRef,
  onChange,
  onRemove,
}: {
  draft: Draft;
  page: PageSize;
  noteRef: React.RefObject<HTMLTextAreaElement | null>;
  onChange: (draft: Draft) => void;
  onRemove: () => void;
}) {
  const textId = useId();
  return (
    <div className="flex flex-col gap-3">
      {draft.type === "note" && (
        <div className="space-y-1.5">
          <label htmlFor={textId} className="block text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">
            Texto de la nota
          </label>
          <textarea id={textId} ref={noteRef} rows={4} className={inputCls} value={draft.text} onChange={(e) => onChange({ ...draft, text: e.target.value })} />
        </div>
      )}
      <ColorField label="Color" value={draft.color} onChange={(color) => onChange({ ...draft, color })} />
      {"width" in draft && (
        <NumberField label="Grosor" value={draft.width} min={0.5} max={LIMITS.width} onChange={(width) => onChange({ ...draft, width })} />
      )}
      {draft.type !== "ink" && (
        <GeometryFields
          geometry={geometryOf(draft)}
          page={page}
          resizable={draft.type !== "note"}
          keepRatio={false}
          onChange={(g) => onChange(withGeometry(draft, g))}
        />
      )}
      <div className="flex justify-end">
        <Button onClick={onRemove}>Quitar la anotación</Button>
      </div>
    </div>
  );
}

function ExistingList({
  loaded,
  removed,
  onToggle,
  onGo,
}: {
  loaded: Loaded;
  removed: Set<string>;
  onToggle: (a: ExistingAnnotation) => void;
  onGo: (page: number) => void;
}) {
  if (loaded.status === "loading")
    return (
      <p role="status" className="text-sm text-app-muted">
        Leyendo las anotaciones…
      </p>
    );
  if (loaded.status === "error")
    return (
      <p role="alert" className="break-words text-sm text-app-danger">
        {loaded.message}
      </p>
    );
  if (loaded.list.length === 0)
    return (
      <p role="status" className="text-sm text-app-muted">
        Este PDF no tiene anotaciones que se puedan quitar.
      </p>
    );
  return (
    <ul aria-label="Anotaciones del PDF" className="scroll-thin flex max-h-72 flex-col gap-2 overflow-y-auto">
      {loaded.list.map((a, i) => {
        const name = `${EXISTING_NAME[a.kind]}${a.reply ? " (respuesta)" : ""} ${onPages(a.pages.length ? a.pages : [a.page])}`;
        return (
          <li key={`${a.page}:${a.index}`} className="flex items-start justify-between gap-2 text-sm">
            <label className="flex min-w-0 items-start gap-2">
              <input
                type="checkbox"
                aria-label={`Quitar ${name}`}
                checked={removed.has(`${a.page}:${a.index}`)}
                onChange={() => onToggle(a)}
                className={`mt-0.5 h-4 w-4 shrink-0 accent-brand-wine ${FOCUS_RING}`}
              />
              <span className="min-w-0">
                <span className="block first-letter:uppercase">{name.replace(/^(el|la) /, "")}</span>
                {a.text && <span className="block break-words text-xs text-app-muted">{a.text}</span>}
              </span>
            </label>
            <Button size="sm" className="shrink-0" aria-label={`Ir a la página ${a.page} (anotación ${i + 1})`} onClick={() => onGo(a.page)}>
              Ir
            </Button>
          </li>
        );
      })}
    </ul>
  );
}

function AnnotateForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const [page, setPage] = useState(1);
  const [tool, setTool] = useState<Tool>("select");
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [removed, setRemoved] = useState<Set<string>>(new Set());
  /** Lo enviado y lo que ya está en una copia. */
  const [sent, setSent] = useState("");
  const [applied, setApplied] = useState("");
  const noteRef = useRef<HTMLTextAreaElement>(null);

  const existing = useExisting(item);
  const markupPages = drafts.filter((d) => isMarkup(d.type)).map((d) => d.page);
  const { lines, retry } = useLines(item, isMarkup(tool) ? [...markupPages, page] : markupPages);

  const chosen = existing.status === "ready" ? existing.list.filter((a) => removed.has(`${a.page}:${a.index}`)) : [];
  const op = buildAnnotateOperation(drafts, chosen, lines);
  const version = JSON.stringify(op);
  const task = useDocTask(item, version);
  if (task.job?.estado === "hecho" && applied !== sent) setApplied(sent);

  // Cambios sin aplicar: salir, cambiar de PDF o soltar otro los pregunta.
  const dirty = (drafts.length > 0 || chosen.length > 0) && version !== applied;
  useEffect(() => {
    useEditor.getState().setUnsaved(dirty, WHAT);
  }, [dirty]);

  let empty: string | null = null;
  if (!item) empty = "Añade un PDF para ver sus páginas.";
  else if (item.status === "loading") empty = "Abriendo el PDF…";
  else if (item.status !== "ready" || !item.pages) empty = "Todavía no se pueden mostrar las páginas.";

  const size: PageSize = item?.pages?.[page - 1] ?? [1, 1];
  const selected = drafts.find((d) => d.id === selectedId);
  const unreadable = Object.entries(lines)
    .filter(([p, l]) => l === "error" && markupPages.includes(Number(p)))
    .map(([p]) => p);

  const update = (id: string, change: (d: Draft) => Draft) => setDrafts((all) => all.map((d) => (d.id === id ? change(d) : d)));
  const remove = (id: string) => {
    setDrafts((all) => all.filter((d) => d.id !== id));
    setSelectedId((s) => (s === id ? null : s));
  };

  const items: EditorItem[] = drafts.map((d) => ({
    id: d.id,
    page: d.page,
    geometry: geometryOf(d),
    label: LABEL[d.type],
    resizable: d.type !== "note",
    render: (scale) => <DraftVisual draft={d} lines={lines} scale={scale} />,
  }));

  return (
    <>
      <PanelNotes>
      <Card title="Herramientas">
        <div className="flex flex-col gap-3">
          <WorkspaceRibbon>
          <div role="group" aria-label="Herramientas" className="flex shrink-0 gap-1 rounded-lg border border-app-line bg-app-card p-1">
            {TOOLS.map((t) => (
              <button
                key={t.value}
                type="button"
                aria-pressed={tool === t.value}
                onClick={() => setTool(t.value)}
                className={`rounded-md px-3 py-1.5 text-xs font-medium transition-colors ${FOCUS_RING} ${
                  tool === t.value ? "bg-brand-wine text-brand-onwine" : "text-app-muted hover:text-app-text"
                }`}
              >
                {t.label}
              </button>
            ))}
          </div>
          </WorkspaceRibbon>
          <p className="text-sm text-app-muted">
            Resaltar, subrayar y tachar se ajustan a las palabras de la zona que marques; si ahí no hay texto (una página escaneada), se
            marca la zona. Con el teclado: elige la herramienta, pulsa Intro sobre la página y ajusta con las flechas. La mano alzada
            solo se puede dibujar con el ratón.
          </p>
          {(tool === "underline" || tool === "strikeout") && (
            <Warning>
              Subrayar y tachar van como en un texto horizontal: si el texto se ve en vertical, la raya no queda debajo ni en medio de
              las letras. Para ese texto, usa Resaltar.
            </Warning>
          )}
          {unreadable.length > 0 && (
            <div role="status" className="flex flex-wrap items-center justify-between gap-2 text-sm">
              <span>No se pudo leer el texto de la página {unreadable.join(", ")}: se marcará la zona dibujada.</span>
              <Button size="sm" onClick={retry}>
                Volver a leer el texto
              </Button>
            </div>
          )}
        </div>
      </Card>
      </PanelNotes>
      {empty ? (
        <Card title="Página">
          <p role="status" className="text-sm text-app-muted">
            {empty}
          </p>
        </Card>
      ) : (
          <WorkspacePage
            docId={item?.docId}
            pages={item?.pages ?? []}
            page={page}
            onPage={setPage}
            items={items}
            selectedId={selectedId}
            onSelect={setSelectedId}
            tool={TOOLS.find((t) => t.value === tool)?.draw ?? "select"}
            onCreate={(geometry, how) => {
              if (tool === "select") return undefined;
              if (drafts.length >= MAX_ADD) {
                useNav.getState().setNotice(`Como mucho ${MAX_ADD} anotaciones nuevas de una vez.`);
                return undefined;
              }
              const draft = newDraft(tool, page, size, geometry, how);
              if (!draft) return undefined;
              setDrafts((all) => [...all, draft]);
              setSelectedId(draft.id);
              return draft.id;
            }}
            onChange={(id, geometry) => update(id, (d) => withGeometry(d, geometry))}
            onDelete={remove}
            onActivate={(id) => {
              if (drafts.find((d) => d.id === id)?.type === "note") noteRef.current?.focus();
            }}
          />
      )}
      <Card title="Anotación">
        {selected && item?.pages ? (
          <DraftFields
            key={selected.id}
            draft={selected}
            page={item.pages[selected.page - 1]}
            noteRef={noteRef}
            onChange={(next) => update(selected.id, () => next)}
            onRemove={() => remove(selected.id)}
          />
        ) : (
          <p className="text-sm text-app-muted">
            {drafts.length === 0
              ? "Elige una herramienta y haz clic o arrastra sobre la página."
              : `Anotaciones nuevas: ${drafts.length}. Elige una sobre la página para cambiarla.`}
          </p>
        )}
      </Card>
      <Card title="Anotaciones que ya tiene">
        {item?.status === "ready" ? (
          <div className="flex flex-col gap-3">
            <ExistingList
              loaded={existing}
              removed={removed}
              onToggle={(a) =>
                setRemoved((all) => {
                  const next = new Set(all);
                  const id = `${a.page}:${a.index}`;
                  if (!next.delete(id)) next.add(id);
                  return next;
                })
              }
              onGo={(p) => {
                setSelectedId(null);
                setPage(p);
              }}
            />
            {chosen.length > 0 && (
              <Warning>
                Al quitar un comentario se quita también su nota emergente; las respuestas de otros se conservan como comentarios sueltos.
              </Warning>
            )}
          </div>
        ) : (
          <p role="status" className="text-sm text-app-muted">
            Añade un PDF para ver sus anotaciones.
          </p>
        )}
      </Card>
      <PanelNotes>
      <Card title="Antes de aplicar">
        <ul className="list-disc space-y-1 pl-4 text-xs leading-relaxed text-brand-cream-lo">
          <li>Las anotaciones nuevas no llevan tu nombre ni la fecha.</li>
          <li>
            Cualquiera puede ver, cambiar o quitar una anotación con otro visor de PDF: no ocultan nada. Para eliminar algo de verdad está
            Redactar.
          </li>
          <li>Una firma digital deja de ser válida.</li>
        </ul>
      </Card>
      </PanelNotes>
      <DocActions
        label="Anotar PDF"
        verb="Anotar"
        reason={task.fileReason ?? annotateProblem(drafts, chosen, lines)}
        task={task}
        folder={folder}
        setFolder={setFolder}
        onRun={(titulo) => {
          if (!item) return;
          setSent(version);
          void task.submit(buildDocSpec(op, item, folder), titulo(item.path));
        }}
      />
    </>
  );
}

export function AnnotateScreen() {
  return (
    <DocScreen
      list="annotate"
      title="Anotar"
      accent="PDF"
      intro="Resalta, subraya, dibuja o deja notas en una copia del PDF, y quita las anotaciones que sobren. El original no se modifica."
      guard={guardChange}
    >
      {(props) => (
        <>
          <EditorGuard />
          <AnnotateForm {...props} />
        </>
      )}
    </DocScreen>
  );
}
