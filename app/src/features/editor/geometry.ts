/**
 * Geometría del editor de página. Todo va en puntos de la página **tal como la muestra el visor**
 * (giro ya aplicado), origen arriba a la izquierda: `DocInfo.pages` da esas medidas. La pantalla
 * solo es una escala, que sale del recuadro real del elemento (vale para cualquier zoom).
 */

import type { Box2, PageSize } from "../../ipc/types";

export type Point = [number, number];

/** Un recuadro, un segmento o un trazo: lo que el editor sabe colocar, mover y redimensionar. */
export type Geometry = { at: Box2 } | { from: Point; to: Point } | { points: Point[] };

/** Ancho y alto mínimos de un recuadro, en puntos. */
export const MIN_SIZE = 4;

interface ScreenRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

const clamp = (v: number, min: number, max: number) => Math.min(Math.max(v, min), max);

/** A centésimas de punto. */
export const round = (v: number) => Math.round(v * 100) / 100 || 0;

const point = (x: number, y: number): Point => [round(x), round(y)];

/** De una posición en pantalla (`clientX/Y`) a puntos, sin salirse de la página. */
export function screenToPoint(client: { x: number; y: number }, rect: ScreenRect, [width, height]: PageSize): Point {
  if (!(rect.width > 0) || !(rect.height > 0)) return [0, 0];
  return point(
    clamp(((client.x - rect.left) * width) / rect.width, 0, width),
    clamp(((client.y - rect.top) * height) / rect.height, 0, height),
  );
}

/** De puntos a píxeles desde la esquina de la página en pantalla. */
export function pointToScreen([x, y]: Point, rect: { width: number }, [width]: PageSize): Point {
  const scale = rect.width / width;
  return [x * scale, y * scale];
}

export function boxFromPoints([ax, ay]: Point, [bx, by]: Point): Box2 {
  return { x: round(Math.min(ax, bx)), y: round(Math.min(ay, by)), w: round(Math.abs(bx - ax)), h: round(Math.abs(by - ay)) };
}

/** El recuadro que ocupa una figura. */
export function bounds(g: Geometry): Box2 {
  if ("at" in g) return g.at;
  const points = "points" in g ? g.points : [g.from, g.to];
  let [minX, minY] = points[0];
  let [maxX, maxY] = points[0];
  // Sin `Math.min(...)`: un trazo puede tener miles de puntos.
  for (const [x, y] of points) {
    minX = Math.min(minX, x);
    minY = Math.min(minY, y);
    maxX = Math.max(maxX, x);
    maxY = Math.max(maxY, y);
  }
  return { x: round(minX), y: round(minY), w: round(maxX - minX), h: round(maxY - minY) };
}

/** Aplica `change` a todos los puntos de un segmento o trazo, conservando lo demás. */
function mapPoints<G extends Geometry>(g: G, change: (p: Point) => Point): G {
  if ("points" in g) return { ...g, points: (g as { points: Point[] }).points.map(change) };
  const line = g as unknown as { from: Point; to: Point };
  return { ...g, from: change(line.from), to: change(line.to) };
}

/**
 * Desplaza la figura sin sacarla de la página. Con `anchorOnly` (un texto, cuyo recuadro es una
 * estimación que puede salirse) solo se limita su esquina superior izquierda.
 */
export function moveBy<G extends Geometry>(g: G, dx: number, dy: number, [width, height]: PageSize, anchorOnly = false): G {
  const box = bounds(g);
  // Lo que ya estaba más allá del límite no se trae de vuelta: solo no avanza más.
  const limit = (at: number, size: number, max: number) => Math.max(at, anchorOnly ? max - MIN_SIZE : max - size, 0);
  const x = clamp(box.x + dx, 0, limit(box.x, box.w, width));
  const y = clamp(box.y + dy, 0, limit(box.y, box.h, height));
  if ("at" in g) return { ...g, at: { ...box, x: round(x), y: round(y) } };
  return mapPoints(g, ([px, py]) => point(px + x - box.x, py + y - box.y));
}

/**
 * Cambia el tamaño: un recuadro crece desde su esquina superior izquierda (con `keepRatio`, en
 * proporción), un segmento mueve su final y un trazo se estira.
 */
export function resizeBy<G extends Geometry>(g: G, dw: number, dh: number, page: PageSize, keepRatio = false): G {
  const [width, height] = page;
  if ("from" in g) {
    const [x, y] = (g as unknown as { to: Point }).to;
    return { ...g, to: point(clamp(x + dw, 0, width), clamp(y + dh, 0, height)) };
  }
  const box = bounds(g);
  const maxW = Math.max(MIN_SIZE, width - box.x);
  const maxH = Math.max(MIN_SIZE, height - box.y);
  let w = clamp(box.w + dw, MIN_SIZE, maxW);
  let h = clamp(box.h + dh, MIN_SIZE, maxH);
  if (keepRatio && box.w > 0 && box.h > 0) {
    const ratio = box.h / box.w;
    w = dw !== 0 ? w : h / ratio;
    w = Math.min(w, maxW, maxH / ratio);
    h = w * ratio;
  }
  if ("at" in g) return { ...g, at: { x: box.x, y: box.y, w: round(w), h: round(h) } };
  // Un trazo recto (sin ancho o sin alto) solo se estira en el otro sentido.
  const sx = box.w > 0 ? w / box.w : 1;
  const sy = box.h > 0 ? h / box.h : 1;
  return mapPoints(g, ([px, py]) => point(box.x + (px - box.x) * sx, box.y + (py - box.y) * sy));
}

/** Un recuadro de `w` × `h` centrado en `center`, encajado en la página. */
export function centered(w: number, h: number, [cx, cy]: Point, page: PageSize): Box2 {
  return placed(w, h, [cx - w / 2, cy - h / 2], page);
}

/** Un recuadro de `w` × `h` con su esquina en `corner`, encajado en la página. */
export function placed(w: number, h: number, [x, y]: Point, [width, height]: PageSize): Box2 {
  const boxW = Math.min(w, width);
  const boxH = Math.min(h, height);
  return {
    x: round(clamp(x, 0, width - boxW)),
    y: round(clamp(y, 0, height - boxH)),
    w: round(boxW),
    h: round(boxH),
  };
}
