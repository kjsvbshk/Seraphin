/**
 * Miniaturas de las páginas de un documento abierto, como botones que se pueden marcar. Solo
 * montan su imagen las que están a la vista (o cerca), así un PDF de cientos de páginas no pide
 * todas a la vez. Una sola parada de tabulador: dentro se navega con las flechas.
 */

import { Check, Trash2 } from "lucide-react";
import { memo, useCallback, useRef, useState, type KeyboardEvent } from "react";
import { pageUrl } from "../../ipc/client";
import type { PageSize } from "../../ipc/types";
import { useWorkspace } from "../workspace/Workspace";
import { arrowStep, gridCells, useVisibleCells } from "./grid";

/** Ancho de la miniatura en píxeles CSS. */
const WIDTH = 104;

export type ThumbTone = "brand" | "danger";

const Thumb = memo(function Thumb({
  page,
  ratio,
  src,
  selected,
  label,
  tone,
  tabbable,
  disabled,
  onToggle,
  onFocus,
}: {
  page: number;
  /** Ancho / alto. */
  ratio: number;
  /** `null` mientras está fuera de la vista. */
  src: string | null;
  selected: boolean;
  label: string;
  tone: ThumbTone;
  tabbable: boolean;
  disabled: boolean;
  onToggle: (page: number) => void;
  onFocus: (page: number) => void;
}) {
  const Icon = tone === "danger" ? Trash2 : Check;
  const mark = tone === "danger" ? "border-app-danger text-app-danger" : "border-brand-wine-hi text-brand-cream";
  return (
    <button
      type="button"
      data-cell={page}
      aria-pressed={selected}
      aria-label={label}
      aria-disabled={disabled || undefined}
      tabIndex={tabbable ? 0 : -1}
      onClick={() => {
        if (!disabled) onToggle(page);
      }}
      onFocus={() => onFocus(page)}
      // Filo por fuera: el foco se distingue también sobre una miniatura ya marcada.
      className={`relative flex flex-col items-center gap-1 rounded-md border-2 p-1 outline-none focus-visible:outline-1 focus-visible:outline-solid focus-visible:outline-brand-cream-lo ${
        selected ? `${mark} bg-app-card` : "border-transparent text-app-muted hover:border-app-line"
      }`}
    >
      <span
        className="block overflow-hidden rounded-sm border border-app-line bg-app-card"
        style={{ width: WIDTH, aspectRatio: String(ratio) }}
      >
        {src && (
          <img
            src={src}
            alt=""
            decoding="async"
            draggable={false}
            className={`h-full w-full ${selected && tone === "danger" ? "opacity-40" : ""}`}
          />
        )}
      </span>
      <span className="flex items-center gap-1 text-[10px] tabular-nums">
        {selected && <Icon size={10} aria-hidden="true" />}
        {page}
      </span>
    </button>
  );
});

export function PageThumbs({
  docId,
  pages,
  selected,
  selectedLabel,
  tone = "brand",
  disabled = false,
  onToggle,
}: {
  /** `undefined` mientras el documento se (re)abre: se ven los huecos. */
  docId: string | undefined;
  pages: PageSize[];
  /** Páginas marcadas (base 1). */
  selected: ReadonlySet<number>;
  /** Lo que se dice de una página marcada, p. ej. «se borrará». */
  selectedLabel: string;
  tone?: ThumbTone;
  disabled?: boolean;
  onToggle: (page: number) => void;
}) {
  // En el espacio de trabajo ocupa el centro: sin tope de alto.
  const roomy = useWorkspace() !== null;
  const root = useRef<HTMLDivElement>(null);
  const visible = useVisibleCells(root, pages.length);
  const [current, setCurrent] = useState(1);
  const toggle = useRef(onToggle);
  toggle.current = onToggle;
  const stableToggle = useCallback((page: number) => toggle.current(page), []);

  const tabbable = Math.min(current, pages.length);

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const cells = gridCells(root.current);
    const at = cells.indexOf(e.target as HTMLButtonElement);
    if (at < 0) return;
    const step = arrowStep(e.key, cells);
    let to: number;
    if (step !== undefined) to = at + step;
    else if (e.key === "Home") to = 0;
    else if (e.key === "End") to = cells.length - 1;
    else return;
    e.preventDefault();
    cells[to]?.focus();
  };

  const dpr = window.devicePixelRatio || 1;

  return (
    <div
      ref={root}
      role="group"
      aria-label="Miniaturas de las páginas"
      onKeyDown={onKeyDown}
      className={`scroll-thin flex ${roomy ? "" : "max-h-[26rem] "}flex-wrap gap-1 overflow-y-auto rounded-md border border-app-line bg-app-bg p-2`}
    >
      {pages.map(([w, h], i) => {
        const page = i + 1;
        const on = selected.has(page);
        return (
          <Thumb
            key={page}
            page={page}
            ratio={w > 0 && h > 0 ? w / h : 1}
            src={docId && visible.has(String(page)) ? pageUrl(docId, i, WIDTH * dpr) : null}
            selected={on}
            label={on ? `Página ${page}, ${selectedLabel}` : `Página ${page}`}
            tone={tone}
            tabbable={page === tabbable}
            disabled={disabled}
            onToggle={stableToggle}
            onFocus={setCurrent}
          />
        );
      })}
    </div>
  );
}
