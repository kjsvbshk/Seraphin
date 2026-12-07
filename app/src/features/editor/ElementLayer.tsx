/**
 * Los elementos de una página sobre su imagen: cada uno es un botón enfocable que se mueve y se
 * redimensiona con el ratón o con las flechas y se borra con Supr.
 */

import type { KeyboardEvent, PointerEvent, ReactNode } from "react";
import type { PageSize } from "../../ipc/types";
import { bounds, moveBy, resizeBy, type Geometry } from "./geometry";

/** Lo que el editor dibuja y manipula, sin saber qué es. */
export interface EditorItem {
  id: string;
  /** Página, desde 1. */
  page: number;
  geometry: Geometry;
  /** Nombre para el lector de pantalla («Rectángulo»). */
  label: string;
  /** Al redimensionar se conserva la proporción (imágenes). */
  keepRatio?: boolean;
  /** `false` si su tamaño no se cambia a mano (el del texto sale de su letra). */
  resizable?: boolean;
  /** Su recuadro es una estimación que puede salirse de la página: al mover solo cuenta la esquina. */
  anchorOnly?: boolean;
  /** Se puede elegir, pero no mover, cambiar de tamaño ni borrar desde la página. */
  locked?: boolean;
  /** El contenido, dentro de su recuadro; `scale` son píxeles por punto. */
  render: (scale: number) => ReactNode;
  /** Mientras se edita en su sitio: lo que ocupa su lugar (un campo de texto), en vez del botón. */
  editing?: (scale: number) => ReactNode;
}

/** Lado mínimo en pantalla, para que una línea recta también se pueda coger. */
const MIN_TARGET = 12;

const ARROWS: Record<string, [number, number]> = {
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  ArrowUp: [0, -1],
  ArrowDown: [0, 1],
};

export const describe = (item: EditorItem) => {
  const box = bounds(item.geometry);
  const n = Math.round;
  return `${item.label}${item.locked ? " (bloqueado)" : ""}, en x ${n(box.x)}, y ${n(box.y)}, ${n(box.w)} por ${n(box.h)} puntos`;
};

export function ElementLayer({
  items,
  page,
  scale,
  selectedId,
  interactive,
  hintId,
  onSelect,
  onChange,
  onDelete,
  onActivate,
  onDragStart,
}: {
  items: EditorItem[];
  /** Medidas de la página en puntos. */
  page: PageSize;
  scale: number;
  selectedId: string | null;
  /** `false` mientras se dibuja: el ratón pasa a la página (el teclado sigue funcionando). */
  interactive: boolean;
  hintId: string;
  onSelect: (id: string | null) => void;
  onChange: (id: string, geometry: Geometry) => void;
  onDelete: (id: string) => void;
  onActivate?: (id: string) => void;
  onDragStart: (e: PointerEvent, item: EditorItem, mode: "move" | "resize") => void;
}) {
  const onKey = (e: KeyboardEvent, item: EditorItem) => {
    const arrow = ARROWS[e.key];
    if (item.locked && (arrow || e.key === "Delete" || e.key === "Backspace")) {
      e.preventDefault();
      e.stopPropagation();
    } else if (arrow) {
      e.preventDefault();
      e.stopPropagation();
      const step = e.shiftKey ? 10 : 1;
      const [dx, dy] = [arrow[0] * step, arrow[1] * step];
      if (!e.ctrlKey) onChange(item.id, moveBy(item.geometry, dx, dy, page, item.anchorOnly));
      else if (item.resizable !== false) onChange(item.id, resizeBy(item.geometry, dx, dy, page, item.keepRatio));
    } else if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      onDelete(item.id);
    } else if (e.key === "Escape") {
      onSelect(null);
    } else if (e.key === "Enter" && onActivate) {
      e.preventDefault();
      e.stopPropagation();
      onSelect(item.id);
      onActivate(item.id);
    }
  };

  return (
    <>
      {items.map((item) => {
        const box = bounds(item.geometry);
        const selected = item.id === selectedId;
        if (item.editing) {
          return (
            <div key={item.id} data-editing={item.id} className="absolute" style={{ left: box.x * scale, top: box.y * scale }}>
              {item.editing(scale)}
            </div>
          );
        }
        return (
          <button
            key={item.id}
            type="button"
            data-item={item.id}
            aria-label={describe(item)}
            aria-pressed={selected}
            aria-describedby={hintId}
            onFocus={() => onSelect(item.id)}
            onClick={() => onSelect(item.id)}
            onDoubleClick={() => onActivate?.(item.id)}
            onKeyDown={(e) => onKey(e, item)}
            onPointerDown={(e) => onDragStart(e, item, "move")}
            className={
              "absolute block touch-none select-none p-0 outline-offset-1 focus-visible:outline-2 focus-visible:outline-brand-wine-hi " +
              (item.locked ? "cursor-default " : "cursor-move ") +
              (selected ? "outline-1 outline-dashed outline-brand-wine-hi " : "") +
              (interactive ? "" : "pointer-events-none")
            }
            style={{
              left: box.x * scale,
              top: box.y * scale,
              width: Math.max(box.w * scale, MIN_TARGET),
              height: Math.max(box.h * scale, MIN_TARGET),
            }}
          >
            {/* En su sitio exacto, aunque el botón sea mayor que el elemento. */}
            <span className="absolute left-0 top-0 block" style={{ width: box.w * scale, height: box.h * scale }}>
              {item.render(scale)}
            </span>
            {selected && !item.locked && item.resizable !== false && (
              // Solo para el ratón: con teclado, Ctrl y las flechas.
              <span
                aria-hidden="true"
                data-handle=""
                onPointerDown={(e) => onDragStart(e, item, "resize")}
                className="absolute -bottom-3 -right-3 flex h-6 w-6 cursor-nwse-resize items-center justify-center"
              >
                <span className="block h-2.5 w-2.5 border border-brand-cream bg-brand-wine" />
              </span>
            )}
          </button>
        );
      })}
    </>
  );
}
