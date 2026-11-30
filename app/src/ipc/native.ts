import { open } from "@tauri-apps/plugin-dialog";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type { UnlistenFn } from "@tauri-apps/api/event";

/** Elegir archivos con el selector nativo (`dialog:allow-open`); Rust vuelve a validar cada ruta. */
export async function pickFiles(opts: {
  title: string;
  filterName: string;
  extensions: string[];
  multiple?: boolean;
}): Promise<string[]> {
  const res = await open({
    title: opts.title,
    multiple: opts.multiple ?? true,
    directory: false,
    filters: [{ name: opts.filterName, extensions: opts.extensions }],
  });
  if (res === null) return [];
  return Array.isArray(res) ? res : [res];
}

export async function pickPdfs(multiple = true): Promise<string[]> {
  return pickFiles({ title: "Elegir PDF", filterName: "PDF", extensions: ["pdf"], multiple });
}

/** Elegir el modelo de un idioma de OCR (`.traineddata`); `null` si se cancela. */
export async function pickTraineddata(): Promise<string | null> {
  const [path] = await pickFiles({
    title: "Elegir idioma de OCR",
    filterName: "Modelo de idioma",
    extensions: ["traineddata"],
    multiple: false,
  });
  return path ?? null;
}

/** Elegir el certificado de la firma digital (`.pfx`/`.p12`); `null` si se cancela. Rust lo valida. */
export async function pickCertificate(): Promise<string | null> {
  const [path] = await pickFiles({
    title: "Elegir certificado",
    filterName: "Certificado con clave privada (.pfx, .p12)",
    extensions: ["pfx", "p12"],
    multiple: false,
  });
  return path ?? null;
}

/** Elegir una carpeta de salida; `null` si se cancela. */
export async function pickFolder(): Promise<string | null> {
  const res = await open({ title: "Elegir carpeta de salida", directory: true, multiple: false });
  return typeof res === "string" ? res : null;
}

export interface DragHandlers {
  onEnter: () => void;
  onLeave: () => void;
  onDrop: (paths: string[]) => void;
}

/** Arrastrar y soltar archivos del sistema sobre la ventana (rutas absolutas). */
export function onFileDrop(h: DragHandlers): Promise<UnlistenFn> {
  return getCurrentWebview().onDragDropEvent((event) => {
    const p = event.payload;
    if (p.type === "enter") h.onEnter();
    else if (p.type === "leave") h.onLeave();
    else if (p.type === "drop") {
      h.onLeave();
      h.onDrop(p.paths);
    }
  });
}
