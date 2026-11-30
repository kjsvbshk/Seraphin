import { describe, expect, it } from "vitest";
import { buildCropOperation, cropBox, cropProblem } from "./crop";

const page: [number, number] = [600, 800];

describe("zona de recorte", () => {
  it("pide una zona y rechaza las menores de 10 × 10", () => {
    expect(cropProblem(null)).toMatch(/Dibuja la zona/);
    expect(cropProblem({ x: 0, y: 0, w: 9.9, h: 50 })).toMatch(/al menos 10 × 10/);
    expect(cropProblem({ x: 0, y: 0, w: 50, h: 9 })).toMatch(/al menos 10 × 10/);
    expect(cropProblem({ x: 0, y: 0, w: 10, h: 10 })).toBeNull();
  });

  it("lo arrastrado se respeta; un clic, el teclado o un gesto minúsculo dan el 60 %", () => {
    const dragged = { x: 100, y: 120, w: 200, h: 300 };
    expect(cropBox(dragged, { click: false, centered: false }, page)).toEqual(dragged);
    expect(cropBox({ x: 300, y: 400, w: 0, h: 0 }, { click: true, centered: true }, page)).toEqual({ x: 120, y: 160, w: 360, h: 480 });
    expect(cropBox({ x: 10, y: 20, w: 0, h: 0 }, { click: true, centered: false }, page)).toEqual({ x: 10, y: 20, w: 360, h: 480 });
    expect(cropBox({ x: 10, y: 20, w: 8, h: 300 }, { click: false, centered: false }, page)).toEqual({ x: 10, y: 20, w: 360, h: 480 });
  });

  it("la operación lleva la zona, la página de referencia y los rangos solo si los hay", () => {
    const area = { x: 1, y: 2, w: 30, h: 40 };
    expect(buildCropOperation(area, 2, "")).toEqual({ op: "crop", area, reference: 2 });
    expect(buildCropOperation(area, 1, " 2-3 ")).toEqual({ op: "crop", area, reference: 1, pages: "2-3" });
  });
});
