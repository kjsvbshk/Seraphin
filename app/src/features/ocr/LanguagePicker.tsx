import { useEffect } from "react";
import { Button } from "../../ui/Button";
import { OCR_LANGS_MAX } from "../convert/settings";
import { FOCUS_RING } from "../../ui/focus";
import { effectiveLangs, ensureOcrLanguages, isInstalled, useOcrLanguages } from "./store";

/**
 * Casillas de los idiomas de OCR instalados (de 1 a 3). Un idioma guardado que ya no está
 * instalado se quita de la selección en cuanto se sabe cuáles hay.
 */
export function LanguagePicker({ value, onChange }: { value: string[]; onChange: (langs: string[]) => void }) {
  const languages = useOcrLanguages((s) => s.languages);
  const failed = useOcrLanguages((s) => s.failed);
  const load = useOcrLanguages((s) => s.load);

  useEffect(ensureOcrLanguages, []);

  // Solo para mostrar: quitar de los ajustes los idiomas que ya no están lo hace el almacén.
  const clean = effectiveLangs(value, languages);

  if (failed) {
    return (
      <div className="flex items-center gap-3">
        <p role="alert" className="text-xs text-app-danger">
          No se pudieron cargar los idiomas de OCR.
        </p>
        <Button size="sm" onClick={() => void load()}>
          Reintentar
        </Button>
      </div>
    );
  }
  if (!languages) {
    return (
      <p className="text-xs text-app-muted" aria-live="polite">
        Cargando idiomas…
      </p>
    );
  }

  const selected = new Set(clean);
  const toggle = (code: string, on: boolean) => {
    const next = on ? [...clean, code] : clean.filter((c) => c !== code);
    if (next.length < 1 || next.length > OCR_LANGS_MAX) return;
    onChange(next);
  };

  return (
    <fieldset>
      <legend className="mb-1.5 text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">
        Idiomas del texto
      </legend>
      <div className="flex flex-wrap gap-x-4 gap-y-1.5">
        {languages.filter(isInstalled).map((l) => {
          const checked = selected.has(l.code);
          const disabled = checked ? selected.size <= 1 : selected.size >= OCR_LANGS_MAX;
          return (
            <label
              key={l.code}
              className={`flex items-center gap-2 text-sm ${disabled ? "cursor-not-allowed text-app-muted" : "cursor-pointer"}`}
            >
              <input
                type="checkbox"
                checked={checked}
                disabled={disabled}
                onChange={(e) => toggle(l.code, e.target.checked)}
                className={`h-4 w-4 accent-brand-wine ${FOCUS_RING}`}
              />
              {l.name}
            </label>
          );
        })}
      </div>
      <p className="mt-1.5 text-xs text-app-muted">Elige de 1 a {OCR_LANGS_MAX} idiomas; más tardan más y leen peor.</p>
    </fieldset>
  );
}
