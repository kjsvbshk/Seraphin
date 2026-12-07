/**
 * Una página del documento con sus elementos encima: navegación, zoom, dibujar recuadros, líneas
 * y trazos, y mover o redimensionar lo colocado. No sabe qué significan los elementos ni procesa
 * archivos; devuelve geometrías en puntos (ver `geometry.ts`). Lo usan Editar y Firmar, y está
 * lo usan también Recortar, Redactar y Anotar.
 */

import { ChevronLeft, ChevronRight, Plus } from "lucide-react";
import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { pageUrl } from "../../ipc/client";
import type { PageSize } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { FOCUS_RING } from "../../ui/focus";
import { TextLayer } from "../text/TextLayer";
import { PAPER } from "./signature";
import { usePageText } from "../text/usePageText";
import type { Zoom } from "../viewer/store";
import { Toolbar } from "../viewer/Toolbar";
import { describe, ElementLayer, type EditorItem } from "./ElementLayer";
import { boxFromPoints, moveBy, resizeBy, screenToPoint, type Geometry, type Point } from "./geometry";

export type { EditorItem };

/** Qué hace el ratón sobre la página: elegir, o dibujar un recuadro, una línea o un trazo. */
export type DrawTool = "select" | "box" | "line" | "ink";

/**
 * Cómo se creó. `click`: sin arrastrar, la geometría no tiene tamaño (quien la recibe pone el
 * suyo). `centered`: con el teclado o el botón, en el centro de la página.
 */
export interface Creation {
  click: boolean;
  centered: boolean;
}

export interface PageEditorProps {
  /** Documento abierto en Rust; sin él se muestra que está cargando. */
  docId: string | undefined;
  /** Medidas de cada página en puntos, como las enseña el visor. */
  pages: PageSize[];
  /** Página a la vista, desde 1. */
  page: number;
  onPage: (page: number) => void;
  /** Los elementos de todas las páginas, en orden de pintado. */
  items: EditorItem[];
  selectedId: string | null;
  onSelect: (id: string | null) => void;
  tool: DrawTool;
  /** Devuelve el id del elemento creado para darle el foco. */
  onCreate: (geometry: Geometry, how: Creation) => string | undefined | void;
  onChange: (id: string, geometry: Geometry) => void;
  onDelete: (id: string) => void;
  /** Intro sobre un elemento (p. ej. ir a escribir su texto). */
  onActivate?: (id: string) => void;
  /** Empieza y acaba un arrastre de un elemento (para contarlo como un solo cambio). */
  onGestureStart?: (id: string) => void;
  onGestureEnd?: () => void;
  /** El zoom, si lo lleva quien lo usa (con `onZoom`); si no, el editor lleva el suyo. */
  zoom?: Zoom;
  onZoom?: (zoom: Zoom) => void;
  /** Sin barra propia y ocupando todo el alto del hueco (el espacio de trabajo de Editar). */
  fill?: boolean;
  /**
   * De qué página del documento (desde 0) sale la imagen de cada una; `null` es una página en
   * blanco. Sin esto, cada página es la suya.
   */
  sources?: (number | null)[];
  /** Algo que se ve sobre la página y bajo los elementos, sin responder al ratón (una marca de agua). */
  overlay?: (scale: number, size: PageSize) => ReactNode;
  /** Algo que va encima de todo y sí responde al ratón y al teclado (los párrafos que se editan). */
  above?: (scale: number, size: PageSize) => ReactNode;
}

/** Puntos PDF a píxeles CSS al 100 %, como en el visor. */
const PX_PER_PT = 96 / 72;
/** Ancho mientras no se ha medido el hueco. */
const FALLBACK_WIDTH = 600;
/** Menos arrastre que esto, en píxeles, es un clic. */
const CLICK_PX = 4;
/** Margen alrededor de la página cuando ocupa todo el hueco (el `p-4` del contenedor). */
const FILL_MARGIN = 16;
/** Puntos de un trazo (el tope de Rust). */
export const MAX_STROKE_POINTS = 20_000;

type Drag =
  | { mode: "draw"; start: Point; points: Point[]; screen: Point }
  | { mode: "move" | "resize"; start: Point; item: EditorItem };

export function PageEditor({
  docId,
  pages,
  page,
  onPage,
  items,
  selectedId,
  onSelect,
  tool,
  onCreate,
  onChange,
  onDelete,
  onActivate,
  onGestureStart,
  onGestureEnd,
  sources,
  overlay,
  above,
  zoom: givenZoom,
  onZoom,
  fill = false,
}: PageEditorProps) {
  const hintId = useId();
  const [ownZoom, setOwnZoom] = useState<Zoom>("fit");
  const zoom = givenZoom ?? ownZoom;
  const setZoom = onZoom ?? setOwnZoom;
  const [available, setAvailable] = useState(0);
  const [availableHeight, setAvailableHeight] = useState(0);
  const [draft, setDraft] = useState<Point[] | null>(null);
  const [focusId, setFocusId] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  const [broken, setBroken] = useState<string | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const surface = useRef<HTMLDivElement>(null);
  const drag = useRef<Drag | null>(null);
  /** Dónde se pulsó sobre una palabra: si no hay arrastre, fue un clic y deselecciona. */
  const textPress = useRef<Point | null>(null);

  const total = pages.length;
  const current = Math.min(Math.max(1, page), Math.max(1, total));
  const size: PageSize = pages[current - 1] ?? [1, 1];
  // «Ajustar»: al ancho; a todo el hueco, la página entera (también cabe a lo alto).
  const fitWidth = fill && availableHeight > 0 ? Math.min(available, (availableHeight * size[0]) / size[1]) : available;
  const width = zoom === "fit" ? fitWidth || FALLBACK_WIDTH : size[0] * PX_PER_PT * zoom;
  const scale = width / size[0];
  const shown = items.filter((i) => i.page === current);
  const selected = shown.find((i) => i.id === selectedId);
  const source = sources ? (sources[current - 1] ?? null) : current - 1;
  const text = usePageText(docId, source ?? 0, total > 0 && source !== null);

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const measure = () => {
      // A todo el hueco hay un margen alrededor de la página.
      const margin = fill ? FILL_MARGIN * 2 : 0;
      setAvailable(Math.max(0, el.clientWidth - margin));
      setAvailableHeight(Math.max(0, el.clientHeight - margin));
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [fill]);

  useEffect(() => {
    if (!focusId) return;
    surface.current?.querySelector<HTMLElement>(`[data-item="${focusId}"]`)?.focus();
    setFocusId(null);
  }, [focusId]);

  const goTo = (next: number) => {
    const target = Math.min(Math.max(1, next), total);
    if (target === current) return;
    onSelect(null);
    onPage(target);
  };

  const create = (geometry: Geometry, how: Creation) => {
    const id = onCreate(geometry, how);
    if (id) setFocusId(id);
  };

  const createAtCenter = () => {
    const middle: Point = [size[0] / 2, size[1] / 2];
    if (tool === "box") create({ at: { x: middle[0], y: middle[1], w: 0, h: 0 } }, { click: true, centered: true });
    else if (tool === "line") create({ from: middle, to: middle }, { click: true, centered: true });
  };

  const remove = (id: string) => {
    onDelete(id);
    surface.current?.focus();
  };

  const pointAt = (e: PointerEvent): Point =>
    screenToPoint({ x: e.clientX, y: e.clientY }, surface.current!.getBoundingClientRect(), size);

  const capture = (e: PointerEvent) => {
    // Para seguir recibiendo el arrastre fuera de la página.
    surface.current?.setPointerCapture?.(e.pointerId);
    setDragging(true);
  };

  const startItemDrag = (e: PointerEvent, item: EditorItem, mode: "move" | "resize") => {
    e.stopPropagation();
    if (e.button !== 0) return;
    onSelect(item.id);
    if (item.locked) return;
    onGestureStart?.(item.id);
    drag.current = { mode, start: pointAt(e), item };
    capture(e);
  };

  const onPointerDown = (e: PointerEvent) => {
    if (e.button !== 0) return;
    if (tool === "select") {
      // Sobre una palabra puede empezar una selección de texto: el elemento elegido se queda
      // hasta saber si fue solo un clic. Sin capturar el puntero: la selección es del navegador.
      if (e.target instanceof Element && e.target.closest("[data-word]")) textPress.current = [e.clientX, e.clientY];
      else {
        textPress.current = null;
        onSelect(null);
      }
      return;
    }
    // Sin seleccionar la imagen ni robar el foco al elemento que se va a crear.
    e.preventDefault();
    const start = pointAt(e);
    drag.current = { mode: "draw", start, points: [start], screen: [e.clientX, e.clientY] };
    setDraft([start]);
    capture(e);
  };

  const onPointerMove = (e: PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    const now = pointAt(e);
    if (d.mode === "draw") {
      const last = d.points[d.points.length - 1];
      if (tool !== "ink") d.points = [d.start, now];
      else if (d.points.length < MAX_STROKE_POINTS && Math.hypot(now[0] - last[0], now[1] - last[1]) >= 0.5) {
        d.points = [...d.points, now];
      }
      setDraft(d.points);
      return;
    }
    const [dx, dy] = [now[0] - d.start[0], now[1] - d.start[1]];
    onChange(
      d.item.id,
      d.mode === "move" ? moveBy(d.item.geometry, dx, dy, size, d.item.anchorOnly) : resizeBy(d.item.geometry, dx, dy, size, d.item.keepRatio),
    );
  };

  const endDrag = (e: PointerEvent, cancelled: boolean) => {
    const pressed = textPress.current;
    textPress.current = null;
    if (pressed && !cancelled && Math.hypot(e.clientX - pressed[0], e.clientY - pressed[1]) < CLICK_PX) onSelect(null);
    const d = drag.current;
    drag.current = null;
    if (d && d.mode !== "draw") onGestureEnd?.();
    setDraft(null);
    setDragging(false);
    if (!d || d.mode !== "draw" || cancelled) return;
    const end = pointAt(e);
    const click = Math.hypot(e.clientX - d.screen[0], e.clientY - d.screen[1]) < CLICK_PX;
    const how = { click, centered: false };
    if (tool === "ink") create({ points: d.points }, how);
    else if (tool === "line") create({ from: d.start, to: click ? d.start : end }, how);
    else if (tool === "box") create({ at: click ? { x: d.start[0], y: d.start[1], w: 0, h: 0 } : boxFromPoints(d.start, end) }, how);
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.target !== e.currentTarget) return;
    if (e.key === "Enter" || e.key === " ") {
      if (tool === "box" || tool === "line") {
        e.preventDefault();
        createAtCenter();
      }
    } else if (e.key === "PageDown" || e.key === "PageUp") {
      e.preventDefault();
      goTo(current + (e.key === "PageDown" ? 1 : -1));
    } else if (e.key === "Escape") {
      onSelect(null);
    }
  };

  const dpr = window.devicePixelRatio || 1;
  const src = docId && source !== null ? pageUrl(docId, source, Math.min(4096, width * dpr)) : null;

  return (
    <div className={fill ? "flex h-full min-h-0 flex-col" : "overflow-hidden rounded-md border border-app-line"}>
      {!fill && (
        <Toolbar label="Página y zoom" zoom={zoom} page={current - 1} pageCount={total} onZoom={setZoom} onGoto={(i) => goTo(i + 1)}>
          <Button size="sm" aria-label="Página anterior" disabled={current <= 1} onClick={() => goTo(current - 1)}>
            <ChevronLeft size={14} aria-hidden="true" />
          </Button>
          <Button size="sm" aria-label="Página siguiente" disabled={current >= total} onClick={() => goTo(current + 1)}>
            <ChevronRight size={14} aria-hidden="true" />
          </Button>
        </Toolbar>
      )}
      <div
        ref={scroller}
        className={`scroll-thin overflow-auto bg-app-bg [scrollbar-gutter:stable] ${fill ? "min-h-0 flex-1 p-4" : "max-h-[70vh]"}`}
      >
        <div
          ref={surface}
          role="group"
          aria-label={`Página ${current} de ${total}`}
          aria-describedby={hintId}
          tabIndex={0}
          onKeyDown={onKey}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={(e) => endDrag(e, false)}
          onPointerCancel={(e) => endDrag(e, true)}
          className={`relative mx-auto touch-none select-none overflow-clip ${tool === "select" ? "" : "cursor-crosshair"} ${FOCUS_RING}`}
          style={{ width, height: size[1] * scale }}
        >
          {source === null && <div data-blank="" className="absolute inset-0" style={{ background: PAPER }} />}
          {!src && source !== null && (
            <p role="status" className="p-4 text-sm text-app-muted">
              Cargando la página…
            </p>
          )}
          {src && broken === src && (
            <p role="alert" className="p-4 text-sm text-app-danger">
              No se pudo mostrar la página.
            </p>
          )}
          {src && broken !== src && (
            <img src={src} alt="" draggable={false} onError={() => setBroken(src)} className="pointer-events-none block h-full w-full" />
          )}
          {source !== null && text?.status === "ready" && text.text.lines.length > 0 && (
            <TextLayer text={text.text} scale={scale} selectable={tool === "select"} />
          )}
          {overlay && (
            <div aria-hidden="true" className="pointer-events-none absolute inset-0 overflow-hidden">
              {overlay(scale, size)}
            </div>
          )}
          <ElementLayer
            items={shown}
            page={size}
            scale={scale}
            selectedId={selectedId}
            interactive={tool === "select"}
            hintId={hintId}
            onSelect={onSelect}
            onChange={onChange}
            onDelete={remove}
            onActivate={onActivate}
            onDragStart={startItemDrag}
          />
          {above?.(scale, size)}
          {draft && draft.length > 0 && (
            <svg
              aria-hidden="true"
              className="pointer-events-none absolute inset-0 h-full w-full fill-none stroke-brand-wine-hi"
              viewBox={`0 0 ${size[0]} ${size[1]}`}
              preserveAspectRatio="none"
              strokeWidth={2 / scale}
            >
              {tool === "box" ? (
                (() => {
                  const box = boxFromPoints(draft[0], draft[draft.length - 1]);
                  return <rect x={box.x} y={box.y} width={box.w} height={box.h} strokeDasharray={6 / scale} />;
                })()
              ) : (
                <polyline points={draft.map((p) => p.join(",")).join(" ")} />
              )}
            </svg>
          )}
        </div>
      </div>
      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-app-line bg-app-panel px-3 py-1.5">
        <p id={hintId} className="text-xs text-app-muted">
          Flechas: mover · Ctrl + flechas: tamaño · Mayús: de 10 en 10 · Supr: borrar · Intro sobre la página: añadir
        </p>
        {tool !== "ink" && (
          <Button size="sm" disabled={tool === "select"} onClick={createAtCenter}>
            <Plus size={12} aria-hidden="true" />
            Añadir al centro de la página
          </Button>
        )}
      </div>
      <p aria-live="polite" className="sr-only">
        {selected && !dragging ? describe(selected) : ""}
      </p>
    </div>
  );
}
