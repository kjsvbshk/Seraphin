import { Moon, Sun } from "lucide-react";
import type { ReactNode } from "react";
import { useTheme } from "./theme";

/** `actions`: navegación y herramientas de la app, a la derecha del título. */
export function AppHeader({ actions }: { actions?: ReactNode }) {
  const { theme, toggle } = useTheme();

  const label = theme === "dark" ? "Cambiar a tema claro" : "Cambiar a tema oscuro";

  return (
    <header className="flex items-center gap-2.5 border-b border-app-line bg-app-panel px-4 py-2">
      <img data-splash-target="" src="/favicon.svg" className="h-6 w-6 rounded-[5px]" alt="" />
      <span className="text-base font-bold tracking-tight text-brand-cream">Seraphin</span>
      <span className="text-[10px] uppercase tracking-[0.18em] text-app-muted">PDF</span>
      <div className="ml-auto flex items-center gap-2">{actions}</div>
      <button
        type="button"
        onClick={toggle}
        aria-label={label}
        title={label}
        className="rounded border border-app-line bg-app-card px-1.5 py-1 text-app-text hover:border-brand-wine-hi focus:border-brand-wine-hi"
      >
        {theme === "dark" ? <Sun size={14} aria-hidden="true" /> : <Moon size={14} aria-hidden="true" />}
      </button>
    </header>
  );
}
