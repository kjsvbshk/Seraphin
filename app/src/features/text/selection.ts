/** Qué palabras de una capa de texto están seleccionadas, como recuadros en puntos de la página. */

import type { Box2, SelectableText } from "../../ipc/types";

const round = (v: number) => Math.round(v * 100) / 100;

function union(a: Box2, b: Box2): Box2 {
  const [x, y] = [Math.min(a.x, b.x), Math.min(a.y, b.y)];
  return { x, y, w: round(Math.max(a.x + a.w, b.x + b.w) - x), h: round(Math.max(a.y + a.h, b.y + b.h) - y) };
}

/**
 * Un recuadro por línea, de la primera a la última palabra seleccionada de `layer` (la capa que
 * pinta `text`). Vacío si no hay selección o no toca esta capa.
 */
export function selectedRects(layer: Element, text: SelectableText): Box2[] {
  const selection = window.getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) return [];
  const range = selection.getRangeAt(0);
  const rects: Box2[] = [];
  let last = -1;
  for (const span of layer.querySelectorAll<HTMLElement>("[data-word]")) {
    if (!range.intersectsNode(span)) continue;
    const [line, index] = (span.dataset.word ?? "").split(":").map(Number);
    const word = text.lines[line]?.[index];
    if (!word) continue;
    const box: Box2 = { x: word.x, y: word.y, w: word.w, h: word.h };
    if (line === last) rects[rects.length - 1] = union(rects[rects.length - 1], box);
    else rects.push(box);
    last = line;
  }
  return rects;
}
