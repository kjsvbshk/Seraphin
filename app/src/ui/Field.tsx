import { useId, type InputHTMLAttributes } from "react";

/** Aspecto de un campo, sin ancho, relleno ni tamaño de letra. */
export const inputBase = "rounded-md border border-app-line bg-app-card text-app-text outline-none focus:border-brand-wine-hi";

export const inputCls = `w-full px-2.5 py-1.5 text-sm ${inputBase}`;

interface Props extends InputHTMLAttributes<HTMLInputElement> {
  label: string;
  error?: string;
}

export function Field({ label, error, className = "", ...rest }: Props) {
  const id = useId();
  const errId = `${id}-err`;
  return (
    <div className="space-y-1.5">
      <label htmlFor={id} className="block text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">
        {label}
      </label>
      <input
        id={id}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? errId : undefined}
        className={`${inputCls} ${error ? "border-app-danger" : ""} ${className}`}
        {...rest}
      />
      {error && (
        <p id={errId} role="alert" className="text-xs text-app-danger">
          {error}
        </p>
      )}
    </div>
  );
}
