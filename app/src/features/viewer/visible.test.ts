import { describe, expect, it } from "vitest";
import { visiblePages } from "./visible";

const heights = Array.from({ length: 10 }, () => 100);

describe("visiblePages", () => {
  it("devuelve solo los índices visibles ± overscan", () => {
    // visibles: 5 y 6 (500–700); con overscan 2: 3..8
    expect(visiblePages(heights, 500, 200, 2)).toEqual([3, 4, 5, 6, 7, 8]);
  });

  it("recorta al inicio y al final", () => {
    expect(visiblePages(heights, 0, 100, 2)).toEqual([0, 1, 2]);
    expect(visiblePages(heights, 900, 100, 2)).toEqual([7, 8, 9]);
  });

  it("usa overscan 2 por defecto y admite alturas distintas", () => {
    expect(visiblePages([300, 100, 100, 100, 100, 100], 0, 250)).toEqual([0, 1, 2]);
  });

  it("tiene en cuenta el hueco entre páginas", () => {
    // con hueco 10: la página 1 empieza en 110
    expect(visiblePages(heights, 110, 50, 0, 10)).toEqual([1]);
  });

  it("lista vacía", () => {
    expect(visiblePages([], 0, 500)).toEqual([]);
  });
});
