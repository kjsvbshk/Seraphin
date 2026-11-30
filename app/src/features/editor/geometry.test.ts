import { describe, expect, it } from "vitest";
import type { PageSize } from "../../ipc/types";
import { bounds, boxFromPoints, centered, moveBy, pointToScreen, resizeBy, screenToPoint } from "./geometry";

/** Vertical, apaisada (una vertical girada 90°) y pequeña. */
const SIZES: PageSize[] = [
  [595, 842],
  [842, 595],
  [200, 300],
];
const ZOOMS = [0.5, 1, 4 / 3, 2.5, 4];

describe("pantalla <-> puntos", () => {
  it("ida y vuelta a cualquier zoom y con la página girada", () => {
    for (const page of SIZES) {
      for (const zoom of ZOOMS) {
        const rect = { left: 37, top: -120, width: page[0] * zoom, height: page[1] * zoom };
        for (const p of [[0, 0], [12.5, 40], [page[0], page[1]], [page[0] / 3, page[1] / 7]] as const) {
          const [sx, sy] = pointToScreen([p[0], p[1]], rect, page);
          const back = screenToPoint({ x: rect.left + sx, y: rect.top + sy }, rect, page);
          expect(back[0]).toBeCloseTo(p[0], 1);
          expect(back[1]).toBeCloseTo(p[1], 1);
        }
      }
    }
  });

  it("origen arriba a la izquierda y recortado a la página", () => {
    const rect = { left: 10, top: 20, width: 421, height: 297.5 };
    expect(screenToPoint({ x: 10, y: 20 }, rect, [842, 595])).toEqual([0, 0]);
    expect(screenToPoint({ x: 110, y: 70 }, rect, [842, 595])).toEqual([200, 100]);
    expect(screenToPoint({ x: -50, y: 9999 }, rect, [842, 595])).toEqual([0, 595]);
  });

  it("un recuadro sin medidas en pantalla no da valores no finitos", () => {
    expect(screenToPoint({ x: 5, y: 5 }, { left: 0, top: 0, width: 0, height: 0 }, [600, 800])).toEqual([0, 0]);
  });
});

describe("figuras", () => {
  const page: PageSize = [600, 800];

  it("el rectángulo se arma en cualquier sentido", () => {
    expect(boxFromPoints([50, 60], [10, 90])).toEqual({ x: 10, y: 60, w: 40, h: 30 });
  });

  it("mover no se sale de la página", () => {
    expect(moveBy({ at: { x: 10, y: 10, w: 100, h: 50 } }, -50, 900, page)).toEqual({ at: { x: 0, y: 750, w: 100, h: 50 } });
    expect(moveBy({ from: [10, 10], to: [110, 10] }, 1000, 5, page)).toEqual({ from: [500, 15], to: [600, 15] });
    expect(moveBy({ points: [[1, 1], [3, 5]] }, -10, 1, page)).toEqual({ points: [[0, 2], [2, 6]] });
  });

  it("un texto (recuadro estimado) solo limita su esquina: moverlo en un eje no toca el otro", () => {
    const at = { x: 560, y: 40, w: 1500, h: 17 };
    expect(moveBy({ at }, 0, 10, page, true)).toEqual({ at: { ...at, y: 50 } });
    expect(moveBy({ at }, -10, 0, page, true)).toEqual({ at: { ...at, x: 550 } });
    // La esquina no sale de la página.
    expect(moveBy({ at }, 900, -900, page, true)).toEqual({ at: { ...at, x: 596, y: 0 } });
    // Lo que ya está más allá no se trae de vuelta al moverlo en el otro eje.
    expect(moveBy({ at: { ...at, x: 599 } }, 0, 1, page, true)).toEqual({ at: { ...at, x: 599, y: 41 } });
  });

  it("redimensionar respeta la página, el mínimo y la proporción", () => {
    const at = { x: 500, y: 10, w: 50, h: 25 };
    expect(resizeBy({ at }, 1000, 0, page)).toEqual({ at: { x: 500, y: 10, w: 100, h: 25 } });
    expect(resizeBy({ at }, -1000, -1000, page)).toEqual({ at: { x: 500, y: 10, w: 4, h: 4 } });
    expect(resizeBy({ at }, 10, 0, page, true)).toEqual({ at: { x: 500, y: 10, w: 60, h: 30 } });
    expect(resizeBy({ at }, 0, 5, page, true)).toEqual({ at: { x: 500, y: 10, w: 60, h: 30 } });
    expect(resizeBy({ at }, 1000, 0, page, true)).toEqual({ at: { x: 500, y: 10, w: 100, h: 50 } });
  });

  it("redimensionar una línea mueve su final y un trazo escala desde su esquina", () => {
    expect(resizeBy({ from: [10, 10], to: [20, 10] }, 5, 7, page)).toEqual({ from: [10, 10], to: [25, 17] });
    expect(resizeBy({ points: [[10, 10], [20, 30]] }, 10, 20, page)).toEqual({ points: [[10, 10], [30, 50]] });
  });

  it("recuadro de cada figura y recuadro centrado", () => {
    expect(bounds({ from: [30, 5], to: [10, 9] })).toEqual({ x: 10, y: 5, w: 20, h: 4 });
    expect(bounds({ points: [[3, 4], [1, 9]] })).toEqual({ x: 1, y: 4, w: 2, h: 5 });
    expect(centered(100, 40, [300, 400], page)).toEqual({ x: 250, y: 380, w: 100, h: 40 });
    expect(centered(900, 40, [0, 0], page)).toEqual({ x: 0, y: 0, w: 600, h: 40 });
  });
});
