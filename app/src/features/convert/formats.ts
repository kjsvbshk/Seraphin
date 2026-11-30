import type { Capabilities, Format } from "../../ipc/types";
import { canConvert, extensionsOf } from "../capabilities/store";

/** Formatos que presenta «Convertir a PDF» (las imágenes tienen su propia pantalla). */
export const DOC_FORMATS: readonly Format[] = [
  "doc", "docx", "odt", "rtf", "txt", "hwp", "epub", "pages",
  "xls", "xlsx", "ods", "csv", "tsv",
  "ppt", "pptx", "odp",
  "html", "zip",
];

/** Los que algún motor convierte a PDF ahora; sin capacidades cargadas, todos los conocidos. */
export function docSources(caps: Capabilities | null): Format[] {
  return DOC_FORMATS.filter((f) => canConvert(caps, f, "pdf"));
}

export function docExtensions(caps: Capabilities | null): string[] {
  return docSources(caps).flatMap(extensionsOf);
}

/** Formato de un archivo según su extensión, si es de los de esta pantalla. */
export function docFormatOf(ext: string): Format | null {
  const e = ext.toLowerCase();
  return DOC_FORMATS.find((f) => extensionsOf(f).includes(e)) ?? null;
}

export function docFormatOfPath(path: string): Format | null {
  const name = path.split(/[\\/]/).pop() ?? path;
  const dot = name.lastIndexOf(".");
  return dot < 0 ? null : docFormatOf(name.slice(dot + 1));
}
