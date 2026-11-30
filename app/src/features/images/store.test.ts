import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/client", () => ({
  imageThumbnail: vi.fn(async (p: string) => (p.endsWith(".heic") ? Promise.reject(new Error("x")) : `data:image/png;base64,${p}`)),
}));

import { useImages } from "./store";

const S = () => useImages.getState();
beforeEach(() => S().clear());

describe("useImages", () => {
  it("añade sin duplicados (sin distinguir mayúsculas ni barras) y conserva el orden", () => {
    S().add(["C:\\a.jpg", "C:\\b.png"]);
    S().add(["c:/A.JPG", "C:\\c.png"]);
    expect(S().items.map((i) => i.path)).toEqual(["C:\\a.jpg", "C:\\b.png", "C:\\c.png"]);
  });

  it("mueve arriba y abajo respetando los extremos", () => {
    S().add(["a.jpg", "b.jpg", "c.jpg"]);
    S().move("a.jpg", -1);
    S().move("c.jpg", 1);
    expect(S().items.map((i) => i.path)).toEqual(["a.jpg", "b.jpg", "c.jpg"]);
    S().move("c.jpg", -1);
    expect(S().items.map((i) => i.path)).toEqual(["a.jpg", "c.jpg", "b.jpg"]);
  });

  it("carga miniaturas y marca «none» si fallan (HEIC)", async () => {
    S().add(["a.jpg", "b.heic"]);
    await vi.waitFor(() => expect(S().items.every((i) => i.thumb !== undefined)).toBe(true));
    expect(S().items[0].thumb).toMatch(/^data:image\/png/);
    expect(S().items[1].thumb).toBe("none");
  });

  it("quita una imagen", () => {
    S().add(["a.jpg", "b.jpg"]);
    S().remove("a.jpg");
    expect(S().items.map((i) => i.path)).toEqual(["b.jpg"]);
  });

  it("quitar o vaciar descarta las miniaturas pendientes", async () => {
    const { imageThumbnail } = await import("../../ipc/client");
    const spy = vi.mocked(imageThumbnail);
    await vi.waitFor(() => expect(S().items.every((i) => i.thumb !== undefined)).toBe(true));
    spy.mockClear();
    S().add(["1.jpg", "2.jpg", "3.jpg", "4.jpg", "5.jpg"]);
    S().clear();
    await new Promise((r) => setTimeout(r, 10));
    expect(spy.mock.calls.length).toBeLessThanOrEqual(3);
  });
});
