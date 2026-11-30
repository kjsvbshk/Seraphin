import { describe, expect, it } from "vitest";
import { buildSpec, isNoop } from "./operation";

describe("buildSpec", () => {
  it("sin contraseñas no envía `passwords`", () => {
    expect(buildSpec({ op: "merge" }, [{ path: "C:/a.pdf" }, { path: "C:/b.pdf" }], null)).toEqual({
      tool: "organize",
      inputs: ["C:/a.pdf", "C:/b.pdf"],
      options: { op: "merge" },
      output: "next_to_input",
    });
  });

  it("con alguna contraseña envía una posición por entrada, y la carpeta elegida", () => {
    expect(buildSpec({ op: "merge" }, [{ path: "C:/a.pdf" }, { path: "C:/b.pdf", password: "s" }], "C:/salida")).toEqual({
      tool: "organize",
      inputs: ["C:/a.pdf", "C:/b.pdf"],
      options: { op: "merge", passwords: [null, "s"] },
      output: { folder: "C:/salida" },
    });
  });
});

describe("isNoop", () => {
  it("unir necesita dos documentos", () => {
    expect(isNoop({ op: "merge" }, [3])).toBe(true);
    expect(isNoop({ op: "merge" }, [3, 1])).toBe(false);
  });

  it("dividir que deja el documento igual", () => {
    expect(isNoop({ op: "split", mode: "each" }, [1])).toBe(true);
    expect(isNoop({ op: "split", mode: "each" }, [2])).toBe(false);
    expect(isNoop({ op: "split", mode: { ranges: ["1-3"] } }, [3])).toBe(true);
    expect(isNoop({ op: "split", mode: { ranges: ["1-2"] } }, [3])).toBe(false);
    expect(isNoop({ op: "split", mode: { ranges: ["1-3", "1"] } }, [3])).toBe(false);
  });

  it("extraer todas en su orden", () => {
    expect(isNoop({ op: "extract", pages: "1, 2-3" }, [3])).toBe(true);
    expect(isNoop({ op: "extract", pages: "3-1" }, [3])).toBe(false);
    expect(isNoop({ op: "extract", pages: "1-3, 1" }, [3])).toBe(false);
  });

  it("borrar siempre cambia algo", () => {
    expect(isNoop({ op: "delete", pages: "1" }, [3])).toBe(false);
  });

  it("girar 0 grados (o vueltas completas) no hace nada", () => {
    expect(isNoop({ op: "rotate", rotations: {} }, [3])).toBe(true);
    expect(isNoop({ op: "rotate", rotations: { "1": 0, "2": 360 } }, [3])).toBe(true);
    expect(isNoop({ op: "rotate", rotations: { "1": 90 } }, [3])).toBe(false);
  });

  it("organizar sin cambios", () => {
    const same = [{ source: 0, page: 1 }, { source: 0, page: 2, rotate: 360 }];
    expect(isNoop({ op: "organize", items: same }, [2])).toBe(true);
    expect(isNoop({ op: "organize", items: [same[1], same[0]] }, [2])).toBe(false);
    expect(isNoop({ op: "organize", items: [same[0]] }, [2])).toBe(false);
    expect(isNoop({ op: "organize", items: [...same, { blank: [100, 100] }] }, [2])).toBe(false);
    expect(isNoop({ op: "organize", items: [{ source: 1, page: 1 }, { source: 1, page: 2 }] }, [2, 2])).toBe(false);
  });
});
