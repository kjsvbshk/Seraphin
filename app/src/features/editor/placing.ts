/** Dónde y con qué tamaño queda un elemento nuevo. */

import type { Box2, PageSize } from "../../ipc/types";
import { bounds, centered, MIN_SIZE, moveBy, placed, type Geometry, type Point } from "./geometry";
import type { Creation } from "./PageEditor";
import type { Stamp } from "./store";

/** El recuadro pedido: el arrastrado, o uno de `w` × `h` donde se hizo clic (o en el centro). */
export function newBox(at: Box2, how: Creation, [w, h]: [number, number], page: PageSize): Box2 {
  if (how.centered) return centered(w, h, [at.x, at.y], page);
  if (how.click) return placed(w, h, [at.x, at.y], page);
  return placed(Math.max(at.w, MIN_SIZE), Math.max(at.h, MIN_SIZE), [at.x, at.y], page);
}

/** Un recuadro con la proporción de la imagen que cabe en la página. */
export function imageBox(at: Box2, how: Creation, stamp: Stamp, width: number, page: PageSize): Box2 {
  const ratio = stamp.width > 0 ? stamp.height / stamp.width : 1;
  const wanted = how.click || at.w < MIN_SIZE ? Math.min(width, page[0] / 2) : at.w;
  const w = Math.min(wanted, page[0], page[1] / ratio);
  const size: [number, number] = [w, w * ratio];
  return how.centered ? centered(...size, [at.x, at.y], page) : placed(...size, [at.x, at.y], page);
}

/** La línea pedida; con un clic, una horizontal de 100 puntos. */
export function newLine({ from, to }: { from: Point; to: Point }, how: Creation, page: PageSize): { from: Point; to: Point } {
  if (!how.click) return { from, to };
  const x = how.centered ? from[0] - 50 : from[0];
  const line: Geometry & { from: Point; to: Point } = { from: [x, from[1]], to: [x + 100, from[1]] };
  // Encajada en la página.
  const box = bounds(line);
  return moveBy(line, Math.min(0, page[0] - box.x - box.w), 0, page);
}
