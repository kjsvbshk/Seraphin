/**
 * La cuadrícula de «Rotar» y «Organizar»: cada celda es un `Item` de `pages.ts`, en su orden y
 * con su giro. Se marca con clic, Espacio o Intro; R gira; con `reorder`, Alt+flechas o arrastrar
 * mueven y Supr quita. Las teclas actúan sobre la selección si la página enfocada está en ella, y
 * si no solo sobre esa. Todo lo de teclado y arrastre tiene además su botón.
 */

import {
  ArrowLeft,
  ArrowRight,
  Check,
  FilePlus2,
  RotateCcw,
  RotateCw,
  Trash2,
  Undo2,
} from "lucide-react";
import {
  memo,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from "react";
import { pageUrl } from "../../ipc/client";
import { Button } from "../../ui/Button";
import { useWorkspace } from "../workspace/Workspace";
import { arrowStep, gridCells, useVisibleCells } from "./grid";
import { displaySize, insertBlank, move, moveBy, remove, rotate, type Item } from "./pages";

/** Lado del cuadrado en el que cabe cada miniatura, en píxeles CSS. */
const BOX = 112;
/** Píxeles que hay que mover el puntero para que sea un arrastre y no un clic. */
const DRAG_FROM = 5;

export interface GridSource {
  /** Documento abierto, mientras lo esté. */
  docId: string | undefined;
  name: string;
  /** Puesto del archivo en la lista (base 1). */
  number: number;
}

interface CellHandlers {
  toggle: (id: string) => void;
  focus: (id: string) => void;
  down: (id: string, e: PointerEvent<HTMLButtonElement>) => void;
  enter: (id: string) => void;
}

const Cell = memo(function Cell({
  id,
  label,
  caption,
  width,
  height,
  turn,
  src,
  blank,
  selected,
  tabbable,
  dragged,
  reorder,
  handlers,
}: {
  id: string;
  label: string;
  caption: string;
  /** Tamaño en pantalla de la hoja, ya girada. */
  width: number;
  height: number;
  turn: number;
  src: string | null;
  blank: boolean;
  selected: boolean;
  tabbable: boolean;
  dragged: boolean;
  reorder: boolean;
  handlers: CellHandlers;
}) {
  const sideways = turn % 180 !== 0;
  return (
    <button
      type="button"
      data-cell={id}
      aria-pressed={selected}
      aria-label={label}
      tabIndex={tabbable ? 0 : -1}
      onClick={() => handlers.toggle(id)}
      onFocus={() => handlers.focus(id)}
      onPointerDown={(e) => handlers.down(id, e)}
      onPointerEnter={() => handlers.enter(id)}
      // Filo por fuera: el foco se distingue también sobre una miniatura ya marcada.
      className={`flex w-32 flex-col items-center gap-1 rounded-md border-2 p-1 outline-none focus-visible:outline-1 focus-visible:outline-solid focus-visible:outline-brand-cream-lo ${
        selected ? "border-brand-wine-hi bg-app-card text-brand-cream" : "border-transparent text-app-muted hover:border-app-line"
      } ${reorder ? "cursor-grab" : ""} ${dragged ? "opacity-60" : ""}`}
    >
      <span className="flex items-center justify-center" style={{ width: BOX, height: BOX }}>
        <span
          data-frame=""
          className={`relative block overflow-hidden rounded-sm border bg-app-card ${
            blank ? "border-dashed border-app-muted" : "border-app-line"
          }`}
          style={{ width, height }}
        >
          {src && (
            <img
              src={src}
              alt=""
              decoding="async"
              draggable={false}
              className="absolute left-1/2 top-1/2 max-w-none"
              // Se gira con CSS lo que qpdf sumará al giro que la página ya trae.
              style={{
                width: sideways ? height : width,
                height: sideways ? width : height,
                transform: `translate(-50%, -50%) rotate(${turn}deg)`,
              }}
            />
          )}
        </span>
      </span>
      <span className="flex max-w-full items-center gap-1 text-[10px] tabular-nums">
        {selected && <Check size={10} className="shrink-0" aria-hidden="true" />}
        <span className="truncate">{caption}</span>
      </span>
    </button>
  );
});

const NONE: ReadonlySet<string> = new Set();

export function PageGrid({
  items,
  sources,
  reorder = false,
  onChange,
  onRestore,
}: {
  items: Item[];
  sources: ReadonlyMap<string, GridSource>;
  /** Además de girar, se pueden mover, quitar e insertar páginas. */
  reorder?: boolean;
  onChange: (items: Item[]) => void;
  onRestore: () => void;
}) {
  // En el espacio de trabajo ocupa el centro: sin tope de alto.
  const roomy = useWorkspace() !== null;
  const root = useRef<HTMLDivElement>(null);
  const [marked, setMarked] = useState(NONE);
  const [current, setCurrent] = useState<string | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);
  const [announcement, setAnnouncement] = useState("");
  const pendingFocus = useRef<string | null>(null);
  const press = useRef<{ id: string; x: number; y: number; dragging: boolean } | null>(null);
  const swallowClick = useRef(false);
  const hintId = useId();

  const selected = useMemo(() => new Set(items.filter((i) => marked.has(i.id)).map((i) => i.id)), [items, marked]);
  const ids = useMemo(() => items.map((i) => i.id).sort().join(), [items]);
  const visible = useVisibleCells(root, ids);
  const tabbable = items.some((i) => i.id === current) ? current : items[0]?.id;

  // Los manejadores de las celdas son estables (memo); leen lo último de aquí.
  const latest = useRef({ items, onChange, reorder });
  latest.current = { items, onChange, reorder };

  // Al mover o quitar, el foco sigue a la página (el navegador lo pierde al recolocar el nodo).
  useLayoutEffect(() => {
    const id = pendingFocus.current;
    if (id === null) return;
    pendingFocus.current = null;
    const cell = gridCells(root.current).find((c) => c.dataset.cell === id);
    (cell ?? root.current)?.focus();
  }, [items]);

  // El puntero puede soltarse fuera de la cuadrícula: el arrastre termina en la ventana.
  useEffect(() => {
    const end = () => {
      // El navegador aún puede dar un clic sobre la celda arrastrada: no debe marcarla.
      if (press.current?.dragging) swallowClick.current = true;
      press.current = null;
      setDragging(null);
    };
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
    return () => {
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
    };
  }, []);

  const handlers = useMemo<CellHandlers>(
    () => ({
      toggle(id) {
        if (swallowClick.current) {
          swallowClick.current = false;
          return;
        }
        setMarked((before) => {
          const next = new Set(before);
          if (!next.delete(id)) next.add(id);
          return next;
        });
      },
      focus: setCurrent,
      // Eventos de puntero: el arrastre HTML5 no funciona porque Tauri intercepta el de la ventana.
      down(id, e) {
        swallowClick.current = false;
        if (!latest.current.reorder || e.button !== 0) return;
        if (e.currentTarget.hasPointerCapture?.(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
        press.current = { id, x: e.clientX, y: e.clientY, dragging: false };
      },
      enter(id) {
        const drag = press.current;
        if (!drag?.dragging || drag.id === id) return;
        const { items, onChange } = latest.current;
        const from = items.findIndex((i) => i.id === drag.id);
        const to = items.findIndex((i) => i.id === id);
        onChange(move(items, from, to));
        setAnnouncement(`Movida a la posición ${to + 1} de ${items.length}.`);
      },
    }),
    [],
  );

  const onPointerMove = (e: PointerEvent) => {
    const drag = press.current;
    if (!drag || drag.dragging || Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < DRAG_FROM) return;
    drag.dragging = true;
    setDragging(drag.id);
  };

  /** Aplica un cambio; `focus` es la página que debe quedarse con el foco. */
  const apply = (next: Item[], message: string, focus?: string | null) => {
    if (next === items) return;
    if (focus !== undefined) pendingFocus.current = focus ?? "";
    onChange(next);
    setAnnouncement(message);
  };

  const turn = (targets: ReadonlySet<string>, delta: number) => {
    const side = delta > 0 ? "derecha" : "izquierda";
    const what = targets.size === 1 ? "Página girada" : `${targets.size} páginas giradas`;
    apply(rotate(items, targets, delta), `${what} a la ${side}.`);
  };

  const shift = (targets: ReadonlySet<string>, offset: number, focus?: string) => {
    const next = moveBy(items, targets, offset);
    if (next === items) return;
    const position = next.findIndex((i) => targets.has(i.id)) + 1;
    apply(next, `Movida a la posición ${position} de ${next.length}.`, focus);
  };

  const discard = (targets: ReadonlySet<string>, from: string | undefined) => {
    const next = remove(items, targets);
    // El foco pasa a la página que ocupa el hueco.
    const at = items.findIndex((i) => i.id === from);
    const before = items.slice(0, Math.max(0, at)).filter((i) => !targets.has(i.id)).length;
    const what = targets.size === 1 ? "Página quitada" : `${targets.size} páginas quitadas`;
    apply(next, `${what}; quedan ${next.length}.`, next[Math.min(before, next.length - 1)]?.id ?? null);
  };

  const addBlank = () => {
    let at = items.length;
    for (let i = items.length - 1; i >= 0; i--) {
      if (selected.has(items[i].id)) {
        at = i + 1;
        break;
      }
    }
    apply(insertBlank(items, at), `Página en blanco en la posición ${at + 1}.`);
  };

  const selectAll = () => setMarked(new Set(items.map((i) => i.id)));

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    swallowClick.current = false;
    const cells = gridCells(root.current);
    const at = cells.indexOf(e.target as HTMLButtonElement);
    if (at < 0) return;
    const id = items[at].id;
    const targets = selected.has(id) ? selected : new Set([id]);
    const step = arrowStep(e.key, cells);
    const key = e.key.toLowerCase();

    if (e.ctrlKey || e.metaKey) {
      if (key !== "a") return;
      selectAll();
    } else if (e.altKey) {
      // `preventDefault` también en «Rotar»: Alt+Izquierda es «atrás» en el WebView.
      if (step === undefined) return;
      if (reorder) shift(targets, step, id);
    } else if (step !== undefined) {
      cells[at + step]?.focus();
    } else if (e.key === "Home" || e.key === "End") {
      cells[e.key === "Home" ? 0 : cells.length - 1]?.focus();
    } else if (key === "r") {
      turn(targets, e.shiftKey ? -90 : 90);
    } else if (e.key === "Delete" && reorder) {
      discard(targets, id);
    } else {
      return;
    }
    e.preventDefault();
  };

  const none = selected.size === 0;
  const dpr = window.devicePixelRatio || 1;

  return (
    <div className="flex flex-col gap-2">
      <p id={hintId} className="text-xs leading-relaxed text-app-muted">
        Muévete con las flechas y marca con Espacio o Intro (Ctrl+A, todas). R gira a la derecha y Mayús+R a la
        izquierda.
        {reorder && " Alt+flechas o arrastrar cambian el orden y Supr quita."}
      </p>
      <div role="group" aria-label="Acciones sobre las páginas" className="flex flex-wrap items-center gap-1">
        <Button size="sm" disabled={items.length === 0} onClick={selectAll}>
          Seleccionar todas
        </Button>
        <Button size="sm" disabled={none} onClick={() => setMarked(NONE)}>
          Quitar selección
        </Button>
        <Button size="sm" disabled={none} onClick={() => turn(selected, -90)}>
          <RotateCcw size={14} aria-hidden="true" />
          Girar a la izquierda
        </Button>
        <Button size="sm" disabled={none} onClick={() => turn(selected, 90)}>
          <RotateCw size={14} aria-hidden="true" />
          Girar a la derecha
        </Button>
        {reorder && (
          <>
            <Button size="sm" disabled={none} onClick={() => shift(selected, -1)}>
              <ArrowLeft size={14} aria-hidden="true" />
              Mover antes
            </Button>
            <Button size="sm" disabled={none} onClick={() => shift(selected, 1)}>
              <ArrowRight size={14} aria-hidden="true" />
              Mover después
            </Button>
            <Button size="sm" onClick={addBlank}>
              <FilePlus2 size={14} aria-hidden="true" />
              Página en blanco
            </Button>
            <Button size="sm" disabled={none} onClick={() => discard(selected, items.find((i) => selected.has(i.id))?.id)}>
              <Trash2 size={14} aria-hidden="true" />
              Quitar páginas
            </Button>
          </>
        )}
        <Button
          size="sm"
          onClick={() => {
            onRestore();
            setMarked(NONE);
            setAnnouncement("Páginas restablecidas.");
          }}
        >
          <Undo2 size={14} aria-hidden="true" />
          Restablecer
        </Button>
        <span className="ml-auto text-xs tabular-nums text-app-muted">
          {selected.size > 0 && `${selected.size} marcadas · `}
          {items.length === 1 ? "1 página" : `${items.length} páginas`}
        </span>
      </div>
      <div
        ref={root}
        role="group"
        aria-label="Páginas"
        aria-describedby={hintId}
        tabIndex={-1}
        onKeyDown={onKeyDown}
        onPointerMove={onPointerMove}
        className={`scroll-thin flex ${roomy ? "" : "max-h-[32rem] "}min-h-24 select-none flex-wrap content-start gap-1 overflow-y-auto rounded-md border border-app-line bg-app-bg p-2`}
      >
        {items.map((item, i) => {
          const [w, h] = displaySize(item);
          const scale = w > 0 && h > 0 ? BOX / Math.max(w, h) : 0;
          const width = scale ? Math.max(1, w * scale) : BOX;
          const height = scale ? Math.max(1, h * scale) : BOX;
          const page = item.kind === "page" ? item : null;
          const source = page ? sources.get(page.source) : undefined;
          const angle = page?.rotate ?? 0;

          let what = "página en blanco";
          let caption = "En blanco";
          if (page) {
            what = `página ${page.page} del PDF ${source?.number} (${source?.name})`;
            caption = sources.size > 1 ? `PDF ${source?.number} · pág. ${page.page}` : `pág. ${page.page}`;
          }
          const turned = angle ? `, girada ${angle} grados` : "";
          const label = reorder
            ? `Posición ${i + 1} de ${items.length}: ${what}${turned}`
            : `Página ${page?.page}${turned}`;

          return (
            <Cell
              key={item.id}
              id={item.id}
              label={label}
              caption={`${reorder ? `${i + 1} · ` : ""}${caption}${angle ? ` · ${angle}°` : ""}`}
              width={width}
              height={height}
              turn={angle}
              src={page && source?.docId && visible.has(item.id) ? pageUrl(source.docId, page.page - 1, BOX * dpr) : null}
              blank={!page}
              selected={selected.has(item.id)}
              tabbable={item.id === tabbable}
              dragged={item.id === dragging}
              reorder={reorder}
              handlers={handlers}
            />
          );
        })}
      </div>
      <p aria-live="polite" className="sr-only">
        {announcement}
      </p>
    </div>
  );
}
