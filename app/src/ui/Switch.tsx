import { useId } from "react";
import { FOCUS_RING } from "./focus";

/**
 * Interruptor. Deshabilitado usa `aria-disabled` (no `disabled`) para seguir siendo enfocable y
 * que el lector de pantalla pueda leer por qué no está disponible (`hint`).
 */
export function Switch({
  checked,
  onChange,
  label,
  disabled = false,
  hint,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label: string;
  disabled?: boolean;
  /** Texto breve junto al interruptor (p. ej. el motivo de que esté deshabilitado). */
  hint?: string;
}) {
  const hintId = useId();
  const button = (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      aria-disabled={disabled || undefined}
      aria-describedby={hint ? hintId : undefined}
      onClick={() => {
        if (!disabled) onChange(!checked);
      }}
      className={
        `relative h-5 w-9 shrink-0 rounded-full border transition-colors focus-visible:border-brand-wine-hi ${FOCUS_RING} ` +
        (disabled ? "cursor-not-allowed opacity-60 " : "") +
        (checked ? "border-brand-wine bg-brand-wine" : "border-app-line bg-app-card")
      }
    >
      <span
        className={
          "absolute top-0.5 h-3.5 w-3.5 rounded-full transition-all " +
          (checked ? "left-[18px] bg-brand-onwine" : "left-0.5 bg-app-muted")
        }
      />
    </button>
  );
  if (!hint) return button;
  return (
    <span className="inline-flex items-center gap-2">
      {button}
      <span id={hintId} className="text-xs text-app-muted">
        {hint}
      </span>
    </span>
  );
}
