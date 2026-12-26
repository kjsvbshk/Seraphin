import { type PageSize } from "../../../ipc/types";
import { bounds, type Geometry, type Point } from "../geometry";
import { useEditor, type EditorElement } from "../store";

/** Cuánto se desplaza lo pegado o duplicado, en puntos. */
const PASTE_OFFSET = 12;

/**
 * La geometría desplazada para una copia y metida en la página `[width, height]`, que puede ser
 * otra y más pequeña que la de origen. De un texto solo cuenta la esquina (su recuadro es estimado).
 */
export function shiftedInto(element: EditorElement, [width, height]: PageSize): Geometry {
  const box = bounds(element);
  const [w, h] = element.type === "text" ? [1, 1] : [box.w, box.h];
  const fit = (at: number, length: number, limit: number) => Math.max(0, Math.min(at + PASTE_OFFSET, limit - length));
  const dx = fit(box.x, w, width) - box.x;
  const dy = fit(box.y, h, height) - box.y;
  const move = ([x, y]: Point): Point => [x + dx, y + dy];
  if ("points" in element) return { points: element.points.map(move) };
  if ("from" in element) return { from: move(element.from), to: move(element.to) };
  return { at: { ...element.at, x: element.at.x + dx, y: element.at.y + dy } };
}

/** Añade una copia de `element` en `page`, desplazada, y la deja elegida. */
export function addCopy(element: EditorElement, page: number, size: PageSize): EditorElement {
  const copy = { ...element, ...shiftedInto(element, size) } as EditorElement;
  useEditor.getState().add(page, copy);
  return copy;
}
