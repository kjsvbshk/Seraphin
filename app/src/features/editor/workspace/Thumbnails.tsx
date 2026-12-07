/** El panel de miniaturas: una por página, con su número; elegir una la pone a la vista. */

import { memo, useEffect, useRef, type KeyboardEvent } from "react";
import { pageUrl } from "../../../ipc/client";
import type { PageSize } from "../../../ipc/types";
import { FOCUS_RING } from "../../../ui/focus";
import { PAPER } from "../signature";

/** Ancho de una miniatura, en píxeles CSS. */
const WIDTH = 112;

export const Thumbnails = memo(function Thumbnails({
  docId,
  pages,
  sources,
  page,
  onPage,
}: {
  /** Documento abierto en Rust; sin él solo se ven los huecos. */
  docId: string | undefined;
  pages: PageSize[];
  /** De qué página del documento (desde 0) es cada miniatura; `null`, una en blanco. Sin esto, la suya. */
  sources?: (number | null)[];
  /** Página a la vista, desde 1. */
  page: number;
  onPage: (page: number) => void;
}) {
  const nav = useRef<HTMLElement>(null);
  const dpr = Math.min(2, window.devicePixelRatio || 1);

  // La actual, siempre a la vista en el panel.
  useEffect(() => {
    nav.current?.querySelector<HTMLElement>('[aria-current="page"]')?.scrollIntoView?.({ block: "nearest" });
  }, [page]);

  const onKey = (e: KeyboardEvent, n: number) => {
    let next: number;
    if (e.key === "ArrowDown") next = Math.min(pages.length, n + 1);
    else if (e.key === "ArrowUp") next = Math.max(1, n - 1);
    else if (e.key === "Home") next = 1;
    else if (e.key === "End") next = pages.length;
    else return;
    e.preventDefault();
    if (next === n) return;
    onPage(next);
    nav.current?.querySelector<HTMLElement>(`[data-thumb="${next}"]`)?.focus();
  };

  return (
    <nav ref={nav} aria-label="Páginas" className="scroll-thin flex min-h-0 flex-1 flex-col items-center gap-3 overflow-y-auto p-3">
      {pages.map(([w, h], i) => {
        const n = i + 1;
        const current = n === page;
        const source = sources ? (sources[i] ?? null) : i;
        return (
          <button
            key={n}
            type="button"
            data-thumb={n}
            aria-label={source === null ? `Página ${n}, en blanco` : `Página ${n}`}
            aria-current={current ? "page" : undefined}
            // Una sola parada de tabulador: dentro se anda con las flechas.
            tabIndex={current ? 0 : -1}
            onClick={() => onPage(n)}
            onKeyDown={(e) => onKey(e, n)}
            className={`group flex shrink-0 flex-col items-center gap-1 rounded-md p-1 ${FOCUS_RING}`}
          >
            <span
              className={
                "block overflow-hidden rounded-sm border bg-app-card " +
                (current ? "border-brand-wine-hi outline outline-1 outline-brand-wine-hi" : "border-app-line group-hover:border-brand-wine-hi")
              }
              style={{ width: WIDTH, height: Math.max(1, Math.round((WIDTH * h) / w)) }}
            >
              {source === null && <span data-blank="" className="block h-full w-full" style={{ background: PAPER }} />}
              {docId && source !== null && (
                <img
                  src={pageUrl(docId, source, WIDTH * dpr)}
                  alt=""
                  loading="lazy"
                  decoding="async"
                  draggable={false}
                  className="block h-full w-full"
                />
              )}
            </span>
            <span className={`text-[10px] tabular-nums ${current ? "font-semibold text-brand-cream" : "text-app-muted"}`}>{n}</span>
          </button>
        );
      })}
    </nav>
  );
});
