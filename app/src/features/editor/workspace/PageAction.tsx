import { FOCUS_RING } from "../../../ui/focus";

/** Una acción sobre la página actual, bajo las miniaturas: palabra corta a la vista, nombre entero para el lector. */
export function PageAction({ label, text, disabled, onClick }: { label: string; text: string; disabled?: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={onClick}
      className={`rounded border border-app-line bg-app-card px-1.5 py-1 text-xs font-semibold text-app-text hover:border-brand-wine-hi disabled:pointer-events-none disabled:opacity-40 ${FOCUS_RING}`}
    >
      {text}
    </button>
  );
}
