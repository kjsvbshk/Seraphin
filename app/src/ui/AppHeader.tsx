import type { ButtonHTMLAttributes, ReactNode } from "react";
import { FOCUS_RING } from "./focus";

/** Botón de la cabecera: sin caja hasta que está activo (`aria-pressed`). */
export function HeaderButton({ className = "", ...rest }: ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button
      type="button"
      className={
        `inline-flex h-8 shrink-0 items-center gap-2 whitespace-nowrap rounded-md border border-transparent px-2.5 text-[13px] font-semibold text-app-text/70 hover:text-app-text ` +
        "aria-pressed:border-app-text/15 aria-pressed:bg-app-card aria-pressed:text-brand-cream " +
        `disabled:pointer-events-none disabled:opacity-40 ${FOCUS_RING} ${className}`
      }
      {...rest}
    />
  );
}

/** `actions`: navegación y herramientas de la app, a la derecha del título. */
export function AppHeader({ actions }: { actions?: ReactNode }) {
  return (
    <header className="flex h-[54px] shrink-0 items-center gap-2.5 border-b border-app-line bg-app-panel px-4">
      <img data-splash-target="" src="/favicon.svg" className="h-8 w-8 shrink-0 rounded-[7px]" alt="" />
      <span className="text-[19px] font-bold tracking-[-0.03em] text-brand-cream">Seraphin</span>
      <span className="ml-0.5 text-[10px] uppercase tracking-[0.28em] text-app-muted">PDF</span>
      <div className="ml-auto flex items-center gap-1.5">{actions}</div>
    </header>
  );
}
