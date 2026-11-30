/** Las zonas de «Redactar» y su operación. Puro, sin interfaz. */

import type { DocOperation, RedactArea } from "../../ipc/types";
import type { PlacedItem } from "./store";

/** El tope de Rust. */
export const MAX_AREAS = 500;

export function redactAreas(items: PlacedItem[]): RedactArea[] {
  return items.flatMap(({ page, element }) => (element.type === "rect" ? [{ page, at: { ...element.at } }] : []));
}

/** Por qué no se puede redactar, o `null`. */
export function redactProblem(areas: RedactArea[]): string | null {
  return areas.length === 0 ? "Marca al menos una zona." : null;
}

/** «3 zonas en las páginas 1 y 2.» */
export function pagesSummary(areas: RedactArea[]): string {
  const pages = [...new Set(areas.map((a) => a.page))].sort((a, b) => a - b);
  const last = pages[pages.length - 1];
  const where = pages.length === 1 ? `la página ${last}` : `las páginas ${pages.slice(0, -1).join(", ")} y ${last}`;
  return `${areas.length} ${areas.length === 1 ? "zona" : "zonas"} en ${where}.`;
}

export function buildRedactOperation(areas: RedactArea[], keepText: boolean): DocOperation {
  return { op: "redact", areas, keep_text: keepText };
}
