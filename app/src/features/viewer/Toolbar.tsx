import { Minus, Plus } from "lucide-react";
import { useState, type FormEvent, type ReactNode } from "react";
import { Button } from "../../ui/Button";
import { inputBase } from "../../ui/Field";
import type { Zoom } from "./store";

export const ZOOM_STEPS = [0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4] as const;

/** Siguiente nivel de zoom (arriba o abajo); «ajustar» cuenta como 100 %. */
export function stepZoom(z: Zoom, dir: 1 | -1): number {
  const cur = z === "fit" ? 1 : z;
  if (dir === 1) return ZOOM_STEPS.find((s) => s > cur + 1e-6) ?? ZOOM_STEPS[ZOOM_STEPS.length - 1];
  return [...ZOOM_STEPS].reverse().find((s) => s < cur - 1e-6) ?? ZOOM_STEPS[0];
}

export function Toolbar({
  zoom,
  page,
  pageCount,
  onZoom,
  onGoto,
  label = "Visor",
  bare = false,
  notice,
  children,
}: {
  zoom: Zoom;
  page: number;
  pageCount: number;
  onZoom: (z: Zoom) => void;
  onGoto: (index: number) => void;
  label?: string;
  /** Sin caja propia: va dentro de otra barra. */
  bare?: boolean;
  /** Algo que decir de la página a la vista (p. ej. que no tiene texto). */
  notice?: string;
  /** Controles propios de quien la usa, al final. */
  children?: ReactNode;
}) {
  const [draft, setDraft] = useState<string | null>(null);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const n = Number.parseInt(draft ?? "", 10);
    if (Number.isFinite(n)) onGoto(Math.min(pageCount, Math.max(1, n)) - 1);
    setDraft(null);
  };

  return (
    <div
      className={bare ? "flex shrink-0 items-center gap-2" : "flex items-center gap-2 border-b border-app-line bg-app-panel px-3 py-1.5"}
      role="toolbar"
      aria-label={label}
    >
      <Button size="sm" aria-label="Reducir zoom" title="Reducir zoom (Ctrl+-)" onClick={() => onZoom(stepZoom(zoom, -1))}>
        <Minus size={14} aria-hidden="true" />
      </Button>
      <span className="w-12 text-center text-xs tabular-nums text-app-text" aria-live="polite">
        {zoom === "fit" ? "Ajuste" : `${Math.round(zoom * 100)} %`}
      </span>
      <Button size="sm" aria-label="Aumentar zoom" title="Aumentar zoom (Ctrl+=)" onClick={() => onZoom(stepZoom(zoom, 1))}>
        <Plus size={14} aria-hidden="true" />
      </Button>
      <Button size="sm" aria-pressed={zoom === "fit"} onClick={() => onZoom("fit")}>
        Ajustar al ancho
      </Button>
      <div className="mx-1 h-5 w-px bg-app-line" />
      <form onSubmit={submit} className="flex shrink-0 items-center gap-1.5 text-xs text-app-muted">
        <label htmlFor="goto-page" className="sr-only">
          Ir a página
        </label>
        <input
          id="goto-page"
          inputMode="numeric"
          className={`${inputBase} w-14 px-1.5 py-1 text-center text-xs tabular-nums`}
          value={draft ?? String(page + 1)}
          onFocus={(e) => e.currentTarget.select()}
          onChange={(e) => setDraft(e.target.value.replace(/\D/g, ""))}
          onBlur={() => setDraft(null)}
          title="Ir a página"
        />
        <span className="whitespace-nowrap tabular-nums" aria-hidden="true">
          de {pageCount}
        </span>
        <span className="sr-only">{`Página ${page + 1} de ${pageCount}`}</span>
      </form>
      {children}
      {notice && (
        <p role="status" title={notice} className="ml-auto min-w-0 truncate text-xs text-app-muted">
          {notice}
        </p>
      )}
    </div>
  );
}
