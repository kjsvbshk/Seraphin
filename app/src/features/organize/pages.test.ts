import { describe, expect, it } from "vitest";
import {
  EMPTY,
  displaySize,
  insertBlank,
  move,
  moveBy,
  remove,
  rotate,
  sync,
  toOperation,
  toRotation,
  type Arrangement,
  type Item,
  type Source,
} from "./pages";

const A4: [number, number] = [595, 842];
const source = (id: string, n: number, extra: Partial<Source> = {}): Source => ({
  id,
  path: `C:/${id}.pdf`,
  status: "ready",
  pages: Array.from({ length: n }, () => A4),
  ...extra,
});
const ids = (items: Item[]) => items.map((i) => i.id);
const seed = (...sources: Source[]): Arrangement => sync(EMPTY, sources);

describe("move, rotate, remove, insertBlank", () => {
  const four = () => seed(source("a", 4)).items;

  it("move lleva una página a otra posición y no hace nada fuera de rango", () => {
    const items = four();
    expect(ids(move(items, 3, 0))).toEqual(["a:4", "a:1", "a:2", "a:3"]);
    expect(move(items, 0, 4)).toBe(items);
    expect(move(items, 1, 1)).toBe(items);
  });

  it("moveBy desplaza la selección conservando su orden y se para en el borde", () => {
    const items = four();
    const sel = new Set(["a:2", "a:3"]);
    expect(ids(moveBy(items, sel, -1))).toEqual(["a:2", "a:3", "a:1", "a:4"]);
    expect(ids(moveBy(items, sel, -5))).toEqual(["a:2", "a:3", "a:1", "a:4"]);
    expect(ids(moveBy(items, sel, 1))).toEqual(["a:1", "a:4", "a:2", "a:3"]);
  });

  it("rotate acumula y una vuelta completa vuelve a 0", () => {
    const items = four();
    const sel = new Set(["a:1"]);
    let out = items;
    for (let i = 0; i < 3; i++) out = rotate(out, sel, 90);
    expect(out[0]).toMatchObject({ rotate: 270 });
    expect(rotate(out, sel, 90)[0]).toMatchObject({ rotate: 0 });
    expect(rotate(items, sel, -90)[0]).toMatchObject({ rotate: 270 });
    expect(displaySize(out[0])).toEqual([842, 595]);
    expect(out[1]).toBe(items[1]);
  });

  it("la página en blanco mide lo que se ve de la vecina, y al girarla cambia de lado", () => {
    const turned = rotate(four(), new Set(["a:2"]), 90);
    const out = insertBlank(turned, 2);
    expect(out[2]).toMatchObject({ kind: "blank", size: [842, 595] });
    expect(insertBlank(turned, 0)[0]).toMatchObject({ size: A4 });
    expect(insertBlank([], 0)[0]).toMatchObject({ size: [595.28, 841.89] });
    expect(rotate(out, new Set([out[2].id]), 90)[2]).toMatchObject({ size: A4 });
    expect(insertBlank(out, 2)[2].id).not.toBe(out[2].id);
  });

  it("los lados de la página en blanco quedan dentro de lo que admite el motor", () => {
    const odd = seed(source("h", 1, { pages: [[20000, 1]] })).items;
    expect(insertBlank(odd, 1)[1]).toMatchObject({ size: [14400, 3] });
  });

  it("remove quita las marcadas", () => {
    expect(ids(remove(four(), new Set(["a:1", "a:3"])))).toEqual(["a:2", "a:4"]);
  });
});

describe("sync", () => {
  it("añade cada archivo listo una vez y no recupera lo quitado", () => {
    const a = source("a", 2);
    let arr = seed(a, source("b", 1, { status: "loading", pages: undefined }));
    expect(ids(arr.items)).toEqual(["a:1", "a:2"]);
    expect(sync(arr, [a])).toBe(arr);
    arr = { ...arr, items: remove(arr.items, new Set(["a:1"])) };
    arr = sync(arr, [a, source("b", 1)]);
    expect(ids(arr.items)).toEqual(["a:2", "b:1"]);
  });

  it("quitar un archivo quita sus páginas; sin archivos no queda nada", () => {
    let arr = seed(source("a", 1), source("b", 1));
    arr = { ...arr, items: insertBlank(arr.items, 1) };
    arr = sync(arr, [source("b", 1)]);
    expect(arr.items.map((i) => i.kind)).toEqual(["blank", "page"]);
    expect(sync(arr, []).items).toEqual([]);
  });

  it("si el archivo cambió al reabrirlo, sus páginas se vuelven a leer", () => {
    const arr = seed(source("a", 3));
    expect(ids(sync(arr, [source("a", 2)]).items)).toEqual(["a:1", "a:2"]);
  });
});

describe("toOperation", () => {
  it("envía orden, giros y blancos, y numera solo las entradas que se usan", () => {
    const sources = [source("a", 2), source("b", 2), source("c", 1, { password: "s" })];
    let items = seed(...sources).items;
    items = move(items, 4, 0);
    items = rotate(items, new Set(["b:2"]), 90);
    items = insertBlank(items, 1);
    items = remove(items, new Set(["a:1", "a:2"]));
    const { op, inputs } = toOperation(items, sources);
    expect(inputs.map((i) => i.path)).toEqual(["C:/b.pdf", "C:/c.pdf"]);
    expect(inputs[1].password).toBe("s");
    expect(op).toEqual({
      op: "organize",
      items: [{ source: 1, page: 1 }, { blank: A4 }, { source: 0, page: 1 }, { source: 0, page: 2, rotate: 90 }],
    });
  });

  it("si se quita un archivo, los índices de los demás se recalculan", () => {
    const sources = [source("a", 1), source("b", 1), source("c", 1)];
    const left = [sources[0], sources[2]];
    const { op, inputs } = toOperation(sync(seed(...sources), left).items, left);
    expect(inputs.map((i) => i.id)).toEqual(["a", "c"]);
    expect(op).toEqual({ op: "organize", items: [{ source: 0, page: 1 }, { source: 1, page: 1 }] });
  });

  it("falla antes que enviar una página de un archivo que no está", () => {
    expect(() => toOperation(seed(source("a", 1)).items, [])).toThrow();
  });

  it("toRotation solo lleva las páginas giradas", () => {
    const items = seed(source("a", 3)).items;
    expect(toRotation(items)).toEqual({ op: "rotate", rotations: {} });
    expect(toRotation(rotate(items, new Set(["a:3"]), -90))).toEqual({ op: "rotate", rotations: { "3": 270 } });
  });
});
