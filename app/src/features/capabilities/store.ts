import { create } from "zustand";
import { getCapabilities, refreshEngines, setOfficeAccess } from "../../ipc/client";
import type { Capabilities, Format } from "../../ipc/types";

interface CapsState {
  /** `null` mientras no se ha cargado (o si Rust no respondió): se usan los valores por defecto. */
  caps: Capabilities | null;
  allowOffice: (enabled: boolean) => Promise<void>;
  load: () => Promise<void>;
  /** Vuelve a detectar los motores y actualiza las capacidades. */
  refresh: () => Promise<void>;
}

// Una respuesta de arranque tardía nunca debe restaurar capacidades anteriores.
let generation = 0;
export const useCapabilities = create<CapsState>((set) => ({
  caps: null,
  async load() {
    const start = generation;
    const caps = await getCapabilities();
    if (start === generation) set({ caps });
  },
  async allowOffice(enabled) {
    const caps = await setOfficeAccess(enabled);
    generation++;
    set({ caps });
  },
  async refresh() {
    const start = generation;
    const caps = await refreshEngines();
    if (start === generation) set({ caps });
  },
}));

/** ¿El motor `id` está listo? Sin capacidades cargadas (`undefined`) se asume que no. */
export function engineReady(engines: { id: string; availability: string }[] | undefined, id: string): boolean {
  return engines?.some((e) => e.id === id && e.availability === "ready") ?? false;
}

/** ¿Tesseract está listo? */
export function ocrReady(engines: { id: string; availability: string }[] | undefined): boolean {
  return engineReady(engines, "tesseract");
}

/** Formatos de imagen que la interfaz sabe presentar (qué se acepta de verdad lo dicen las capacidades). */
export const IMAGE_FORMATS: readonly Format[] = ["jpg", "png", "gif", "bmp", "tiff", "webp", "heic"];

/** Extensiones (sin punto) de cada formato con alias; el resto usa su propio nombre. */
const EXTENSIONS: Partial<Record<Format, string[]>> = {
  jpg: ["jpg", "jpeg", "jfif"],
  tiff: ["tif", "tiff"],
  heic: ["heic", "heif"],
  html: ["html", "htm"],
};

export function extensionsOf(f: Format): string[] {
  return EXTENSIONS[f] ?? [f];
}

/** ¿Algún motor registrado convierte `from` → `to`? Sin capacidades cargadas devuelve `fallback`. */
export function canConvert(caps: Capabilities | null, from: Format, to: Format, fallback = true): boolean {
  if (!caps) return fallback;
  return caps.pairs.some((p) => p.from === from && p.to === to);
}

/** Imágenes que se pueden convertir a PDF; sin capacidades, todas las que la interfaz conoce. */
export function imageSources(caps: Capabilities | null): Format[] {
  return IMAGE_FORMATS.filter((f) => canConvert(caps, f, "pdf"));
}

/** Extensiones de esas imágenes (para filtros de diálogos y para enrutar archivos soltados). */
export function imageExtensions(caps: Capabilities | null): string[] {
  return imageSources(caps).flatMap(extensionsOf);
}
