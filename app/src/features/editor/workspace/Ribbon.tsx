/**
 * Las piezas de la cinta del editor: fila de pestañas, grupos de iconos con su rótulo y el menú
 * «Archivo». Solo presentan: lo que hace cada botón lo decide quien las usa.
 */

import type { LucideIcon } from "lucide-react";
import { ChevronDown } from "lucide-react";
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { FOCUS_RING } from "../../../ui/focus";

export interface RibbonTab {
  id: string;
  label: string;
}

/** La fila de pestañas. A su izquierda va lo que se le pase (el menú «Archivo»). */
export function RibbonTabs({
  tabs,
  active,
  onSelect,
  panelId,
  children,
}: {
  tabs: RibbonTab[];
  active: string;
  onSelect: (id: string) => void;
  /** Id del panel (`role="tabpanel"`) con los grupos de la pestaña activa. */
  panelId: string;
  children?: ReactNode;
}) {
  const list = useRef<HTMLDivElement>(null);

  const onKey = (e: KeyboardEvent, index: number) => {
    let next: number;
    if (e.key === "ArrowRight") next = (index + 1) % tabs.length;
    else if (e.key === "ArrowLeft") next = (index - 1 + tabs.length) % tabs.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = tabs.length - 1;
    else return;
    e.preventDefault();
    onSelect(tabs[next].id);
    list.current?.querySelectorAll<HTMLElement>('[role="tab"]')[next]?.focus();
  };

  return (
    <div className="flex items-end gap-1 border-b border-app-line bg-app-panel px-2 pt-1.5">
      {children}
      <div ref={list} role="tablist" aria-label="Cinta de opciones" className="flex items-end gap-0.5">
        {tabs.map((tab, i) => {
          const selected = tab.id === active;
          return (
            <button
              key={tab.id}
              type="button"
              role="tab"
              aria-selected={selected}
              aria-controls={panelId}
              tabIndex={selected ? 0 : -1}
              onClick={() => onSelect(tab.id)}
              onKeyDown={(e) => onKey(e, i)}
              className={
                `-mb-px rounded-t-md border border-b-0 px-3 py-1.5 text-xs ${FOCUS_RING} ` +
                (selected
                  ? "border-app-line bg-app-bg font-semibold text-brand-cream"
                  : "border-transparent text-app-muted hover:text-app-text")
              }
            >
              {tab.label}
            </button>
          );
        })}
      </div>
    </div>
  );
}

/** Un grupo de la cinta: sus botones y, debajo, el rótulo. */
export function RibbonGroup({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div role="group" aria-label={label} className="flex shrink-0 flex-col items-center gap-1 border-r border-app-line px-2.5 last:border-r-0">
      <div className="flex h-8 items-center gap-0.5">{children}</div>
      <span aria-hidden="true" className="text-[9px] font-semibold uppercase leading-none tracking-[0.14em] text-app-muted">
        {label}
      </span>
    </div>
  );
}

/** Un botón de icono de la cinta. Con `pressed` es un conmutador; con `text` enseña su nombre. */
export function RibbonButton({
  icon: Icon,
  label,
  shortcut,
  pressed,
  disabled,
  text = false,
  primary = false,
  onClick,
}: {
  icon: LucideIcon;
  label: string;
  shortcut?: string;
  pressed?: boolean;
  disabled?: boolean;
  text?: boolean;
  /** La acción principal de la pantalla (una sola). */
  primary?: boolean;
  onClick: () => void;
}) {
  let tone = "border-transparent text-app-text hover:border-app-line hover:bg-app-card";
  if (pressed) tone = "border-brand-wine bg-brand-wine text-brand-onwine";
  else if (primary) tone = "border-brand-wine bg-brand-wine text-brand-onwine hover:bg-brand-wine-hi active:bg-brand-wine-lo";
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={pressed}
      title={shortcut ? `${label} (${shortcut})` : label}
      disabled={disabled}
      onClick={onClick}
      className={`inline-flex h-7 min-w-7 items-center justify-center gap-1.5 rounded border px-1.5 text-xs font-medium disabled:pointer-events-none disabled:opacity-40 ${FOCUS_RING} ${tone}`}
    >
      <Icon size={15} strokeWidth={1.75} aria-hidden="true" />
      {text && <span>{label}</span>}
    </button>
  );
}

export interface FileMenuItem {
  label: string;
  shortcut?: string;
  disabled?: boolean;
  onSelect: () => void;
}

/** El menú «Archivo», a la izquierda de las pestañas. */
export function FileMenu({ items }: { items: FileMenuItem[] }) {
  const [open, setOpen] = useState(false);
  const menuId = useId();
  const box = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);

  const options = () => [...(box.current?.querySelectorAll<HTMLElement>('[role="menuitem"]:not([aria-disabled="true"])') ?? [])];

  useEffect(() => {
    if (!open) return;
    options()[0]?.focus();
    const outside = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);

  const close = () => {
    setOpen(false);
    trigger.current?.focus();
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
      return;
    }
    const list = options();
    const at = list.indexOf(document.activeElement as HTMLElement);
    let next: number;
    if (e.key === "ArrowDown") next = (at + 1) % list.length;
    else if (e.key === "ArrowUp") next = (at - 1 + list.length) % list.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = list.length - 1;
    else if (e.key === "Tab") {
      setOpen(false);
      return;
    } else return;
    e.preventDefault();
    list[next]?.focus();
  };

  return (
    <div ref={box} className="relative mb-1 mr-1">
      <button
        ref={trigger}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((o) => !o)}
        className={`inline-flex items-center gap-1 rounded-md border border-app-line bg-app-card px-2.5 py-1 text-xs font-semibold text-app-text hover:border-brand-wine-hi ${FOCUS_RING}`}
      >
        Archivo
        <ChevronDown size={12} aria-hidden="true" />
      </button>
      {open && (
        <div
          id={menuId}
          role="menu"
          aria-label="Archivo"
          onKeyDown={onKey}
          className="absolute left-0 top-full z-30 mt-1 w-56 rounded-md border border-app-line bg-app-panel py-1 shadow-xl"
        >
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              role="menuitem"
              tabIndex={-1}
              aria-disabled={item.disabled || undefined}
              onClick={() => {
                if (item.disabled) return;
                close();
                item.onSelect();
              }}
              className={
                `flex w-full items-center justify-between gap-3 px-3 py-1.5 text-left text-xs ${FOCUS_RING} ` +
                (item.disabled ? "text-app-muted opacity-40" : "text-app-text hover:bg-app-card focus-visible:bg-app-card")
              }
            >
              <span>{item.label}</span>
              {item.shortcut && <code className="rounded bg-app-card px-1 text-[10px] text-app-muted">{item.shortcut}</code>}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
