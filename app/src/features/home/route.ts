/** Enrutado de archivos soltados o elegidos: decide qué hacer con cada ruta según su extensión. */

import type { Capabilities } from "../../ipc/types";
import { imageExtensions } from "../capabilities/store";
import { docExtensions } from "../convert/formats";

export type DropAction =
  | { kind: "open-pdf"; paths: string[] }
  | { kind: "tool"; toolId: "to-pdf" | "images-to-pdf"; paths: string[] }
  | { kind: "unsupported"; paths: string[] };

export function extOf(path: string): string {
  const name = path.split(/[\\/]/).pop() ?? path;
  const dot = name.lastIndexOf(".");
  return dot < 0 ? "" : name.slice(dot + 1).toLowerCase();
}

/**
 * Agrupa las rutas en acciones: PDFs → visor (una pestaña por cada uno), imágenes → «Imágenes a PDF»,
 * documentos/hojas/presentaciones/web/ZIP → «Convertir a PDF» y el resto como no soportado.
 * Orden: visor, herramientas, no soportado; sin grupos vacíos.
 * Qué formatos se aceptan sale de las capacidades de Rust (`caps`); sin ellas, los conocidos.
 */
export function routeDrop(paths: string[], caps: Capabilities | null = null): DropAction[] {
  const imageExts = new Set(imageExtensions(caps));
  const docExts = new Set(docExtensions(caps));
  const pdfs: string[] = [];
  const images: string[] = [];
  const docs: string[] = [];
  const other: string[] = [];
  for (const p of paths) {
    const ext = extOf(p);
    if (ext === "pdf") pdfs.push(p);
    else if (imageExts.has(ext)) images.push(p);
    else if (docExts.has(ext)) docs.push(p);
    else other.push(p);
  }
  const out: DropAction[] = [];
  if (pdfs.length) out.push({ kind: "open-pdf", paths: pdfs });
  if (images.length) out.push({ kind: "tool", toolId: "images-to-pdf", paths: images });
  if (docs.length) out.push({ kind: "tool", toolId: "to-pdf", paths: docs });
  if (other.length) out.push({ kind: "unsupported", paths: other });
  return out;
}
