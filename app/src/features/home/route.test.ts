import { describe, expect, it } from "vitest";
import type { Capabilities } from "../../ipc/types";
import { routeDrop } from "./route";

describe("routeDrop", () => {
  it("un PDF se abre en el visor", () => {
    expect(routeDrop(["C:\\a.pdf"])).toEqual([{ kind: "open-pdf", paths: ["C:\\a.pdf"] }]);
  });

  it("varios PDFs: una sola acción con todas las rutas (una pestaña por cada uno)", () => {
    expect(routeDrop(["a.pdf", "b.PDF"])).toEqual([{ kind: "open-pdf", paths: ["a.pdf", "b.PDF"] }]);
  });

  it("imágenes van a imágenes→PDF", () => {
    expect(routeDrop(["a.jpg", "b.png"])).toEqual([
      { kind: "tool", toolId: "images-to-pdf", paths: ["a.jpg", "b.png"] },
    ]);
  });

  it("mezcla: PDFs al visor e imágenes a la herramienta", () => {
    expect(routeDrop(["a.pdf", "b.jpg"])).toEqual([
      { kind: "open-pdf", paths: ["a.pdf"] },
      { kind: "tool", toolId: "images-to-pdf", paths: ["b.jpg"] },
    ]);
  });

  it("extensión desconocida: no soportado", () => {
    expect(routeDrop(["x.exe"])).toEqual([{ kind: "unsupported", paths: ["x.exe"] }]);
  });

  it("mezcla con no soportados los separa", () => {
    expect(routeDrop(["a.pdf", "x.exe"])).toEqual([
      { kind: "open-pdf", paths: ["a.pdf"] },
      { kind: "unsupported", paths: ["x.exe"] },
    ]);
  });

  it("documentos, hojas, presentaciones, web y ZIP van a «Convertir a PDF»", () => {
    const paths = ["a.docx", "b.XLSX", "c.pptx", "d.htm", "e.zip", "f.epub", "g.pages", "h.hwp", "i.rtf", "j.txt", "k.csv", "l.odt"];
    expect(routeDrop(paths)).toEqual([{ kind: "tool", toolId: "to-pdf", paths }]);
  });

  it("mezcla de PDF, imagen, documento y desconocido: cuatro grupos en orden", () => {
    expect(routeDrop(["a.pdf", "b.png", "c.docx", "x.exe"])).toEqual([
      { kind: "open-pdf", paths: ["a.pdf"] },
      { kind: "tool", toolId: "images-to-pdf", paths: ["b.png"] },
      { kind: "tool", toolId: "to-pdf", paths: ["c.docx"] },
      { kind: "unsupported", paths: ["x.exe"] },
    ]);
  });

  it("lista vacía no produce acciones", () => {
    expect(routeDrop([])).toEqual([]);
  });
});

describe("routeDrop con capacidades de Rust", () => {
  const caps = (froms: Capabilities["sources"]): Capabilities => ({
    sources: froms,
    targets: ["pdf"],
    pairs: froms.map((from) => ({ from, to: "pdf", available: true, engine: "image", reason: null })),
    engines: [],
  });

  it("solo se enrutan a imágenes → PDF los formatos que algún motor convierte", () => {
    expect(routeDrop(["a.jpg", "b.heic"], caps(["jpg"]))).toEqual([
      { kind: "tool", toolId: "images-to-pdf", paths: ["a.jpg"] },
      { kind: "unsupported", paths: ["b.heic"] },
    ]);
  });

  it("los alias de extensión siguen al formato (jpeg, heif, tif)", () => {
    expect(routeDrop(["a.JPEG", "b.heif", "c.tif"], caps(["jpg", "heic", "tiff"]))).toEqual([
      { kind: "tool", toolId: "images-to-pdf", paths: ["a.JPEG", "b.heif", "c.tif"] },
    ]);
  });
});

describe("routeDrop de documentos con capacidades", () => {
  const caps: Capabilities = {
    sources: ["docx"],
    targets: ["pdf"],
    pairs: [{ from: "docx", to: "pdf", available: true, engine: "libre_office", reason: null }],
    engines: [],
  };

  it("solo se enrutan los formatos que algún motor convierte a PDF", () => {
    expect(routeDrop(["a.docx", "b.pptx"], caps)).toEqual([
      { kind: "tool", toolId: "to-pdf", paths: ["a.docx"] },
      { kind: "unsupported", paths: ["b.pptx"] },
    ]);
  });
});
