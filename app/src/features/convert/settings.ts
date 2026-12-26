import { create } from "zustand";
import type { EngineMode } from "../../ipc/types";

const STORAGE_KEY = "sp-settings";

export const TIMEOUT_MIN_SEC = 30;
export const TIMEOUT_MAX_SEC = 1800;
export const TIMEOUT_DEFAULT_SEC = 180;

export const OCR_LANGS_DEFAULT: readonly string[] = ["spa", "eng"];
export const OCR_LANGS_MAX = 3;

export interface Settings {
  engineMode: EngineMode;
  timeoutSec: number;
  /** Idiomas del OCR (códigos de Tesseract): de 1 a 3. */
  ocrLangs: string[];
}

// El permiso para usar Office termina con el proceso, incluso al migrar preferencias.
const MODES: readonly EngineMode[] = ["auto", "libre_office"];

/** Acota el tiempo límite al rango que acepta Rust (30–1800 s); no numérico → valor por defecto. */
export function clampTimeout(value: number): number {
  if (!Number.isFinite(value)) return TIMEOUT_DEFAULT_SEC;
  return Math.min(TIMEOUT_MAX_SEC, Math.max(TIMEOUT_MIN_SEC, Math.round(value)));
}

/** Códigos distintos y no vacíos, hasta 3; `null` si no es una lista válida de 1 a 3 idiomas. */
function cleanLangs(value: unknown): string[] | null {
  if (!Array.isArray(value) || value.some((v) => typeof v !== "string" || v === "")) return null;
  const langs = [...new Set(value as string[])];
  return langs.length >= 1 && langs.length <= OCR_LANGS_MAX ? langs : null;
}

/** Lee los ajustes guardados; cualquier dato ausente o inválido cae al valor por defecto. */
export function readSettings(): Settings {
  const out: Settings = { engineMode: "auto", timeoutSec: TIMEOUT_DEFAULT_SEC, ocrLangs: [...OCR_LANGS_DEFAULT] };
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return out;
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) return out;
    const { engineMode, timeoutSec, ocrLangs } = parsed as Record<string, unknown>;
    if (typeof engineMode === "string" && (MODES as readonly string[]).includes(engineMode)) {
      out.engineMode = engineMode as EngineMode;
    }
    if (typeof timeoutSec === "number") out.timeoutSec = clampTimeout(timeoutSec);
    out.ocrLangs = cleanLangs(ocrLangs) ?? out.ocrLangs;
  } catch {
    /* almacenamiento no disponible o JSON roto: valores por defecto */
  }
  return out;
}

/**
 * Quien tenía Microsoft Office como motor pasa a «Automático»: se le dice una vez. Devuelve el
 * aviso, o `null` si no hay nada que contar.
 */
export function officeModeNotice(): string | null {
  try {
    const saved = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "null") as { engineMode?: unknown } | null;
    if (saved?.engineMode !== "ms_office") return null;
  } catch {
    return null;
  }
  persist(useSettings.getState());
  return "Microsoft Office ya no se activa solo, porque puede descargar contenido de internet. Se usará «Automático». Si lo necesitas, permítelo en Ajustes cada vez que abras Seraphin.";
}

function persist(s: Settings): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ engineMode: s.engineMode === "ms_office" ? "auto" : s.engineMode, timeoutSec: s.timeoutSec, ocrLangs: s.ocrLangs }));
  } catch {
    /* sin almacenamiento: el ajuste solo vale para esta sesión */
  }
}

interface SettingsState extends Settings {
  setEngineMode: (mode: EngineMode) => void;
  setTimeoutSec: (sec: number) => void;
  /** Guarda los idiomas del OCR: duplicados fuera, máximo 3; si no queda ninguno, los de por defecto. */
  setOcrLangs: (langs: string[]) => void;
}

export const useSettings = create<SettingsState>((set, get) => ({
  ...readSettings(),
  setEngineMode(engineMode) {
    set({ engineMode });
    persist(get());
  },
  setTimeoutSec(sec) {
    set({ timeoutSec: clampTimeout(sec) });
    persist(get());
  },
  setOcrLangs(langs) {
    const unique = [...new Set(langs.filter((l) => l !== ""))].slice(0, OCR_LANGS_MAX);
    set({ ocrLangs: unique.length > 0 ? unique : [...OCR_LANGS_DEFAULT] });
    persist(get());
  },
}));

/** Opciones de un trabajo de conversión a PDF: motor elegido y tiempo límite (Rust vuelve a acotarlo). */
export function convertOptions(s: Settings = useSettings.getState()): Record<string, unknown> {
  return { to: "pdf", engine_mode: s.engineMode, timeout_sec: s.timeoutSec };
}
