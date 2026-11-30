import { X } from "lucide-react";
import type { KeyboardEvent } from "react";
import { FOCUS_RING } from "./focus";

export interface TabItem {
  id: string;
  label: string;
}

export function Tabs({
  items,
  activeId,
  onSelect,
  onClose,
  panelId,
}: {
  items: TabItem[];
  activeId: string | null;
  onSelect: (id: string) => void;
  onClose: (id: string) => void;
  /** Id del panel (`role="tabpanel"`) que controla la pestaña activa. */
  panelId: string;
}) {
  const onKey = (e: KeyboardEvent<HTMLButtonElement>, idx: number) => {
    if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
    e.preventDefault();
    const next = items[(idx + (e.key === "ArrowRight" ? 1 : -1) + items.length) % items.length];
    onSelect(next.id);
    queueMicrotask(() => document.getElementById(`tab-${next.id}`)?.focus());
  };

  return (
    <div role="tablist" aria-label="Documentos abiertos" className="scroll-thin flex gap-1 overflow-x-auto border-b border-app-line bg-app-panel px-2 pt-1.5">
      {items.map((t, i) => {
        const active = t.id === activeId;
        return (
          <div
            key={t.id}
            role="presentation"
            className={
              "group flex max-w-56 shrink-0 items-center rounded-t-md border border-b-0 " +
              (active ? "border-app-line bg-app-bg" : "border-transparent hover:border-app-line")
            }
          >
            <button
              id={`tab-${t.id}`}
              type="button"
              role="tab"
              aria-selected={active}
              aria-controls={active ? panelId : undefined}
              tabIndex={active ? 0 : -1}
              title={t.label}
              onClick={() => onSelect(t.id)}
              onKeyDown={(e) => onKey(e, i)}
              className={
                `truncate rounded-tl-md px-3 py-1.5 text-xs ${FOCUS_RING} ` +
                (active ? "font-semibold text-brand-cream" : "text-app-muted hover:text-app-text")
              }
            >
              {t.label}
            </button>
            <button
              type="button"
              aria-label={`Cerrar pestaña ${t.label}`}
              onClick={() => onClose(t.id)}
              className={`mr-1 rounded p-1 text-app-muted hover:text-app-text ${FOCUS_RING}`}
            >
              <X size={12} aria-hidden="true" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
