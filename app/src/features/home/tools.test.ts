import { describe, expect, it } from "vitest";
import { CATEGORIAS, TOOLS, acceptedFormats, toolAvailable } from "./tools";

const SPEC_6 = [
  "Imágenes a PDF", "Documento a PDF", "Hoja de cálculo a PDF", "Presentación a PDF", "Web a PDF",
  "PDF a Word", "PDF a Excel", "PDF a PowerPoint", "PDF a JPG", "PDF a PNG", "PDF a PDF/A", "PDF con OCR",
  "Unir PDF", "Dividir PDF", "Extraer páginas", "Borrar páginas", "Rotar", "Organizar",
  "Editar PDF", "Anotar", "Ver PDF", "Rellenar formularios", "Recortar", "Redactar", "Marca de agua", "Numerar páginas",
  "Firmar", "Firmar con certificado", "Proteger con contraseña", "Desbloquear", "Aplanar",
  "Comprimir PDF",
];

describe("TOOLS", () => {
  it("existen las 5 categorías", () => {
    expect(CATEGORIAS).toEqual(["Convertir", "Organizar", "Editar", "Firmar y seguridad", "Comprimir"]);
    for (const c of CATEGORIAS) expect(TOOLS.some((t) => t.categoria === c)).toBe(true);
  });

  it("cada herramienta del §6 del spec está presente", () => {
    const nombres = TOOLS.map((t) => t.nombre);
    for (const n of SPEC_6) expect(nombres, n).toContain(n);
  });

  it("ids únicos", () => {
    expect(new Set(TOOLS.map((t) => t.id)).size).toBe(TOOLS.length);
  });

  it("en esta fase disponen ver PDF, las conversiones a PDF y desde PDF a imagen y a Office", () => {
    const ok = TOOLS.filter((t) => t.disponible).map((t) => t.id).sort();
    expect(ok).toEqual([
      "annotate", "compress", "crop", "delete-pages", "digital-sign", "doc-to-pdf", "edit", "extract-pages", "flatten", "forms", "images-to-pdf", "merge", "organize", "page-numbers", "pdf-ocr", "pdf-to-excel", "pdf-to-jpg", "pdf-to-pdfa", "pdf-to-png", "pdf-to-pptx",
      "pdf-to-word", "protect", "redact", "rotate", "sheet-to-pdf", "sign", "slides-to-pdf", "split", "unlock", "view-pdf", "watermark", "web-to-pdf",
    ]);
  });

  it("PDF a Word/Excel/PowerPoint convierten a docx/xlsx/pptx", () => {
    const dest = (id: string) => TOOLS.find((t) => t.id === id)?.destino;
    expect(dest("pdf-to-word")).toBe("docx");
    expect(dest("pdf-to-excel")).toBe("xlsx");
    expect(dest("pdf-to-pptx")).toBe("pptx");
  });
});

describe("TOOLS de Organizar", () => {
  const caps = (availability: "ready" | "missing") => ({ sources: [], targets: [], pairs: [], engines: [{ id: "qpdf", availability, detail: null }] });

  it("necesitan qpdf listo", () => {
    for (const id of ["merge", "split", "extract-pages", "delete-pages", "rotate", "organize"]) {
      const tool = TOOLS.find((t) => t.id === id)!;
      expect(toolAvailable(tool, null), id).toBe(true);
      expect(toolAvailable(tool, caps("ready")), id).toBe(true);
      expect(toolAvailable(tool, caps("missing")), id).toBe(false);
      expect(toolAvailable(tool, { ...caps("ready"), engines: [] }), id).toBe(false);
    }
  });
});

describe("TOOLS de seguridad y ajustes", () => {
  it("tool_tiles_available_and_hidden_without_qpdf", () => {
    const caps = (availability: "ready" | "missing") => ({
      sources: [], targets: [], pairs: [],
      engines: [{ id: "qpdf", availability, detail: null }, { id: "digital_sign", availability: "ready" as const, detail: null }],
    });
    for (const id of ["protect", "unlock", "flatten", "compress", "page-numbers", "watermark", "edit", "sign", "crop", "redact", "forms", "annotate", "pdf-to-pdfa", "digital-sign"]) {
      const tool = TOOLS.find((t) => t.id === id)!;
      expect(tool.motor, id).toBe("qpdf");
      expect(toolAvailable(tool, null), id).toBe(true);
      expect(toolAvailable(tool, caps("ready")), id).toBe(true);
      expect(toolAvailable(tool, caps("missing")), id).toBe(false);
    }
  });
});

describe("Firmar con certificado", () => {
  it("solo se ofrece donde Rust anuncia la firma (no existe aún en macOS)", () => {
    const tool = TOOLS.find((t) => t.id === "digital-sign")!;
    const qpdf = { id: "qpdf", availability: "ready" as const, detail: null };
    const sign = { id: "digital_sign", availability: "ready" as const, detail: null };
    const caps = (engines: (typeof qpdf)[]) => ({ sources: [], targets: [], pairs: [], engines });
    expect(toolAvailable(tool, caps([qpdf, sign]))).toBe(true);
    expect(toolAvailable(tool, caps([qpdf]))).toBe(false);
    expect(toolAvailable(tool, caps([sign]))).toBe(false);
  });
});

describe("TOOLS y capacidades", () => {
  const imgToPdf = TOOLS.find((t) => t.id === "images-to-pdf")!;
  const caps = {
    sources: ["jpg", "png"] as const,
    targets: ["pdf"] as const,
    pairs: [
      { from: "jpg" as const, to: "pdf" as const, available: true, engine: "image", reason: null },
      { from: "png" as const, to: "pdf" as const, available: true, engine: "image", reason: null },
    ],
  };
  const c = { sources: [...caps.sources], targets: [...caps.targets], pairs: caps.pairs, engines: [] };

  it("sin capacidades cargadas se usan los valores por defecto", () => {
    expect(toolAvailable(imgToPdf, null)).toBe(true);
    expect(acceptedFormats(imgToPdf, null)).toEqual(imgToPdf.acepta);
  });

  it("las entradas aceptadas salen de lo que Rust convierte", () => {
    expect(acceptedFormats(imgToPdf, c)).toEqual(["jpg", "png"]);
  });

  it("«PDF con OCR» solo está disponible si hay un motor para el par pdf → pdf", () => {
    const ocr = TOOLS.find((t) => t.id === "pdf-ocr")!;
    expect(ocr.destino).toBe("pdf");
    const pair = (from: "pdf" | "docx", to: "pdf" | "docx") => ({ from, to, available: true, engine: "x", reason: null });
    const eng = (availability: "ready" | "missing") => [{ id: "tesseract", availability, detail: null }];
    const caps = (pairs: ReturnType<typeof pair>[], engines: ReturnType<typeof eng>) => ({ sources: ["pdf" as const], targets: ["pdf" as const], pairs, engines });
    expect(toolAvailable(ocr, null)).toBe(true);
    expect(toolAvailable(ocr, caps([pair("pdf", "pdf")], eng("ready")))).toBe(true);
    expect(toolAvailable(ocr, caps([pair("pdf", "docx")], eng("ready")))).toBe(false);
    // El par se emite aunque Tesseract falte (available: false): hace falta el motor listo.
    expect(toolAvailable(ocr, caps([{ ...pair("pdf", "pdf"), available: false }], eng("missing")))).toBe(false);
    expect(toolAvailable(ocr, caps([pair("pdf", "pdf")], eng("missing")))).toBe(false);
    expect(toolAvailable(ocr, caps([pair("pdf", "pdf")], []))).toBe(false);
    // Las demás herramientas no cambian.
    const word = TOOLS.find((t) => t.id === "pdf-to-word")!;
    expect(toolAvailable(word, caps([pair("pdf", "docx")], []))).toBe(true);
  });

  it("sin ningún par para su destino, la herramienta no está disponible", () => {
    expect(toolAvailable(imgToPdf, { sources: [], targets: [], pairs: [], engines: [] })).toBe(false);
  });
});
