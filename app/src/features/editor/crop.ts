/** La zona de «Recortar» y su operación. Puro, sin interfaz. */

import type { Box2, DocOperation, PageSize } from "../../ipc/types";
import { newBox } from "./placing";
import type { Creation } from "./PageEditor";

/** Lado mínimo de la zona, en puntos (Rust vuelve a comprobarlo). */
export const MIN_CROP = 10;
/** Parte de la página que ocupa la zona cuando se crea con un clic o con el teclado. */
const DEFAULT_SHARE = 0.6;

/** Por qué no se puede recortar con esta zona, o `null`. */
export function cropProblem(area: Box2 | null): string | null {
  if (!area) return "Dibuja la zona que quieres conservar.";
  if (area.w < MIN_CROP || area.h < MIN_CROP) return `La zona tiene que medir al menos ${MIN_CROP} × ${MIN_CROP} puntos.`;
  return null;
}

/**
 * La zona de un gesto: lo arrastrado, o, con un clic, con el teclado o si es menor que el mínimo,
 * una zona centrada o con su esquina donde se hizo clic que ocupa el 60 % de cada medida.
 */
export function cropBox(at: Box2, how: Creation, page: PageSize): Box2 {
  const small = at.w < MIN_CROP || at.h < MIN_CROP;
  const wanted: Creation = small ? { click: true, centered: how.centered } : how;
  return newBox(at, wanted, [page[0] * DEFAULT_SHARE, page[1] * DEFAULT_SHARE], page);
}

/**
 * `area` está en puntos del visor de la página `reference` (desde 1); `pages` son rangos
 * (vacío = todas).
 */
export function buildCropOperation(area: Box2, reference: number, pages: string): DocOperation {
  const { x, y, w, h } = area;
  return { op: "crop", area: { x, y, w, h }, reference, ...(pages.trim() && { pages: pages.trim() }) };
}
