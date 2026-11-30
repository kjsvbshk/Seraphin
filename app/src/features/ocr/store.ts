import { create } from "zustand";
import { importOcrLanguage, ocrLanguages, removeOcrLanguage } from "../../ipc/client";
import type { OcrLanguage, SpErrorPayload } from "../../ipc/types";
import { OCR_LANGS_DEFAULT, useSettings } from "../convert/settings";

/** ¿El modelo del idioma está en el equipo (incluido o importado)? */
export function isInstalled(l: OcrLanguage): boolean {
  return l.source !== "missing";
}

/**
 * Los idiomas guardados que siguen instalados, en su orden. Si no queda ninguno, los de por
 * defecto instalados y, en último caso, el primer idioma instalado. Sin lista cargada (`null`)
 * no se toca nada: no se sabe qué hay.
 */
export function effectiveLangs(saved: string[], languages: OcrLanguage[] | null): string[] {
  if (!languages) return saved;
  const installed = new Set(languages.filter(isInstalled).map((l) => l.code));
  const kept = saved.filter((c) => installed.has(c));
  if (kept.length > 0) return kept;
  const defaults = OCR_LANGS_DEFAULT.filter((c) => installed.has(c));
  if (defaults.length > 0) return defaults;
  const first = languages.find(isInstalled);
  return first ? [first.code] : saved;
}

/**
 * Texto de un error para mostrar: el mensaje en español y, si Rust marcó su detalle como apto
 * para el usuario, también el detalle. En `unsupported` el mensaje general («Este formato no
 * está soportado.») engaña cuando hay un motivo propio (p. ej. el rechazo del OCR): solo el motivo.
 */
export function errorText(e: unknown, fallback: string): string {
  if (typeof e !== "object" || e === null) return fallback;
  const o = e as Partial<SpErrorPayload> & { userDetail?: boolean; message?: unknown };
  const message = typeof o.message === "string" && o.message !== "" ? o.message : fallback;
  const detail = o.user_detail === true || o.userDetail === true ? o.detail : null;
  if (typeof detail !== "string" || detail === "") return message;
  return o.code === "unsupported" ? detail : `${message} ${detail}`;
}

/** Guarda la lista y quita de los ajustes los idiomas que ya no están instalados. */
function apply(languages: OcrLanguage[], set: (s: Partial<OcrLanguagesState>) => void): void {
  set({ languages });
  const { ocrLangs, setOcrLangs } = useSettings.getState();
  const kept = effectiveLangs(ocrLangs, languages);
  if (kept.join(",") !== ocrLangs.join(",")) setOcrLangs(kept);
}

interface OcrLanguagesState {
  /** `null` hasta que Rust responde. */
  languages: OcrLanguage[] | null;
  loading: boolean;
  /** La última carga falló. */
  failed: boolean;
  load: () => Promise<void>;
  /** Importa un `.traineddata`; lanza el error de Rust si lo rechaza. */
  importFile: (path: string) => Promise<void>;
  remove: (code: string) => Promise<void>;
}

export const useOcrLanguages = create<OcrLanguagesState>((set, get) => ({
  languages: null,
  loading: false,
  failed: false,
  async load() {
    if (get().loading) return;
    set({ loading: true, failed: false });
    try {
      const languages = await ocrLanguages();
      set({ loading: false });
      apply(languages, set);
    } catch {
      set({ loading: false, failed: true });
    }
  },
  async importFile(path) {
    apply(await importOcrLanguage(path), set);
  },
  async remove(code) {
    apply(await removeOcrLanguage(code), set);
  },
}));

/** Carga la lista de idiomas la primera vez que se necesita. */
export function ensureOcrLanguages(): void {
  const s = useOcrLanguages.getState();
  if (s.languages === null && !s.loading && !s.failed) void s.load();
}
