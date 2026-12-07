/** Confirmar «Aplicar redacción»: dice cuántas marcas y de qué páginas, y que no tiene vuelta atrás. */

import { useEffect, useId, useRef, useState } from "react";
import { Button } from "../../../ui/Button";
import { Check } from "../fields";

/** «la página 2» o «las páginas 1, 3 y 4». */
export function pagesText(pages: number[]): string {
  if (pages.length === 1) return `la página ${pages[0]}`;
  return `las páginas ${pages.slice(0, -1).join(", ")} y ${pages[pages.length - 1]}`;
}

const counted = (n: number) => `${n} ${n === 1 ? "marca" : "marcas"} de redacción`;

export interface RedactionCount {
  count: number;
  /** Páginas (desde 1), en orden y sin repetir. */
  pages: number[];
}

export function ApplyRedactionDialog({
  placed,
  existing,
  onCancel,
  onApply,
}: {
  /** Las marcadas ahora. */
  placed: RedactionCount;
  /** Las que ya traía el PDF. */
  existing: RedactionCount;
  onCancel: () => void;
  onApply: (keepText: boolean) => void;
}) {
  const titleId = useId();
  const textId = useId();
  const box = useRef<HTMLDivElement>(null);
  // Lo normal es conservar el texto de lo que no se redacta (decisión del usuario, 2026-12-06).
  const [imagesOnly, setImagesOnly] = useState(false);
  const cancel = useRef(onCancel);
  cancel.current = onCancel;

  // En el documento, no en el diálogo: si el foco se pierde, Escape y Tab siguen valiendo.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" && e.key !== "Tab") return;
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        cancel.current();
        return;
      }
      const stops = [...(box.current?.querySelectorAll<HTMLElement>("button, input") ?? [])];
      const at = stops.indexOf(document.activeElement as HTMLElement);
      const next = at < 0 ? 0 : (at + (e.shiftKey ? -1 : 1) + stops.length) % stops.length;
      stops[next]?.focus();
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, []);

  useEffect(() => {
    const before = document.activeElement;
    // Lo que no tiene vuelta atrás no es lo que queda bajo el Intro.
    box.current?.querySelector("button")?.focus();
    return () => {
      if (before instanceof HTMLElement && before.isConnected) before.focus();
    };
  }, []);

  const parts = [
    placed.count > 0 ? `${counted(placed.count)} (${pagesText(placed.pages)})` : null,
    existing.count > 0 ? `${counted(existing.count)} que ya traía el PDF (${pagesText(existing.pages)})` : null,
  ].filter((p): p is string => p !== null);

  return (
    <div
      className="fixed inset-0 z-40 flex items-center justify-center bg-app-bg/85 p-6"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) e.preventDefault();
      }}
    >
      <div
        ref={box}
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={textId}
        className="w-full max-w-md rounded-lg border border-app-line bg-app-panel p-4 shadow-xl"
      >
        <h2 id={titleId} className="text-[11px] font-bold uppercase tracking-[0.14em] text-brand-cream-lo">
          Aplicar la redacción
        </h2>
        <div id={textId} className="mt-2 flex flex-col gap-2 text-sm">
          <p>Se va a eliminar de la copia lo que hay bajo {parts.join(" y ")}.</p>
          <p>En la copia no se puede recuperar. El PDF original no cambia.</p>
          <p>
            {imagesOnly
              ? "Todas las páginas pasan a ser imagen: su texto ya no se podrá seleccionar ni buscar."
              : "El resto del documento conserva su texto. Las páginas con algo redactado pueden pasar a ser imagen; revisa la copia antes de compartirla."}
          </p>
        </div>
        <div className="mt-3">
          <Check label="Convertir todas las páginas en imagen (más seguro)" checked={imagesOnly} onChange={setImagesOnly} />
        </div>
        <div className="mt-4 flex justify-end gap-2">
          <Button onClick={onCancel}>Cancelar</Button>
          <Button variant="primary" onClick={() => onApply(!imagesOnly)}>
            Eliminar para siempre
          </Button>
        </div>
      </div>
    </div>
  );
}
