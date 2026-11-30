import { FOCUS_RING } from "./focus";

interface Option<T extends string> {
  value: T;
  label: string;
  /** Opción no elegible (p. ej. un motor sin licencia). */
  disabled?: boolean;
  /** Texto breve bajo la etiqueta (p. ej. el motivo de que esté deshabilitada). */
  hint?: string;
}

export function Segmented<T extends string>({
  options,
  value,
  onChange,
  label,
}: {
  options: Option<T>[];
  value: T;
  onChange: (v: T) => void;
  label: string;
}) {
  return (
    <div role="radiogroup" aria-label={label} className="flex gap-1 rounded-lg border border-app-line bg-app-card p-1">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          disabled={o.disabled}
          onClick={() => onChange(o.value)}
          className={
            `flex-1 rounded-md px-3 py-1.5 text-xs font-medium transition-colors ${FOCUS_RING} ` +
            (o.disabled
              ? "cursor-not-allowed text-app-muted opacity-60"
              : o.value === value
                ? "bg-brand-wine text-brand-onwine"
                : "text-app-muted hover:text-app-text")
          }
        >
          {o.label}
          {o.hint && <span className="block text-[10px] font-normal">{o.hint}</span>}
        </button>
      ))}
    </div>
  );
}
