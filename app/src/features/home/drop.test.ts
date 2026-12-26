import { beforeEach, describe, expect, it, vi } from "vitest";

const openPath = vi.fn();
vi.mock("../../ipc/client", () => ({ imageThumbnail: vi.fn(async () => "none"), openDocument: vi.fn(() => new Promise(() => {})), closeDocument: vi.fn(async () => undefined) }));
vi.mock("../viewer/store", () => ({
  useViewer: { getState: () => ({ openPath }) },
  pathKey: (p: string) => p.toLowerCase(),
}));

import { useImages } from "../images/store";
import { useOrganize } from "../organize/store";
import { useToPdf } from "../convert/store";
import { handleDrop, resolveMixedDrop, useMixedDrop } from "./drop";
import { useNav } from "./nav";

beforeEach(() => {
  openPath.mockReset();
  useToPdf.getState().clear();
  resolveMixedDrop(null);
  useImages.getState().clear();
  useNav.setState({ screen: "home", pdfForImages: null, notice: null });
});

describe("handleDrop", () => {
  it("PDFs: una pestaña por cada uno y pasa al visor", () => {
    handleDrop(["a.pdf", "b.pdf"]);
    expect(openPath).toHaveBeenCalledTimes(2);
    expect(useNav.getState().screen).toBe("viewer");
  });

  it("en PDF a imagen, el PDF pasa a ser la entrada y avisa de los sobrantes", () => {
    useNav.setState({ screen: "pdf-to-images" });
    handleDrop(["a.pdf", "b.pdf"]);
    expect(openPath).not.toHaveBeenCalled();
    expect(useNav.getState().pdfForImages).toBe("a.pdf");
    expect(useNav.getState().notice).toMatch(/primero/);
    expect(useNav.getState().screen).toBe("pdf-to-images");
  });

  it("en Desde PDF, el PDF pasa a ser la entrada y avisa de los sobrantes", () => {
    useNav.setState({ screen: "from-pdf", pdfForOffice: null });
    handleDrop(["a.pdf", "b.pdf"]);
    expect(openPath).not.toHaveBeenCalled();
    expect(useNav.getState().pdfForOffice).toBe("a.pdf");
    expect(useNav.getState().notice).toMatch(/primero/);
    expect(useNav.getState().screen).toBe("from-pdf");
  });

  it("en PDF con OCR, el PDF pasa a ser la entrada y avisa de los sobrantes", () => {
    useNav.setState({ screen: "ocr-pdf", pdfForOcr: null });
    handleDrop(["a.pdf", "b.pdf"]);
    expect(openPath).not.toHaveBeenCalled();
    expect(useNav.getState().pdfForOcr).toBe("a.pdf");
    expect(useNav.getState().notice).toMatch(/primero/);
    expect(useNav.getState().screen).toBe("ocr-pdf");
  });

  it("imágenes: se añaden a la lista y se abre Imágenes a PDF", () => {
    handleDrop(["a.jpg"]);
    expect(useImages.getState().items.map((i) => i.path)).toEqual(["a.jpg"]);
    expect(useNav.getState().screen).toBe("images-to-pdf");
  });

  it("un lote mixto espera una decisión, conserva el orden y abre solo una pantalla", () => {
    const paths = ["b.png", "a.pdf", "c.docx", "a.jpg", "x.exe"];
    handleDrop(paths);
    expect(useMixedDrop.getState().paths).toEqual(paths);
    expect(useNav.getState().screen).toBe("home");
    expect(openPath).not.toHaveBeenCalled();
    expect(useImages.getState().items).toHaveLength(0);
    resolveMixedDrop("to-pdf");
    expect(useNav.getState().screen).toBe("to-pdf");
    expect(openPath).toHaveBeenCalledWith("a.pdf");
    expect(useImages.getState().items.map((i) => i.path)).toEqual(["b.png", "a.jpg"]);
    expect(useToPdf.getState().items.map((i) => i.path)).toEqual(["c.docx"]);
    expect(useMixedDrop.getState().paths).toEqual([]);
  });

  it("cancelar un lote mixto no carga archivos ni retiene rutas", () => {
    handleDrop(["a.pdf", "b.png"]);
    handleDrop(["c.docx"]);
    expect(useMixedDrop.getState().paths).toEqual(["a.pdf", "b.png", "c.docx"]);
    resolveMixedDrop(null);
    expect(useMixedDrop.getState()).toEqual({ paths: [], actions: [] });
    expect(openPath).not.toHaveBeenCalled();
    expect(useImages.getState().items).toHaveLength(0);
    expect(useToPdf.getState().items).toHaveLength(0);
  });

  it("en Unir, los PDF van a su lista aunque lleguen con imágenes o documentos", () => {
    useNav.setState({ screen: "merge" });
    handleDrop(["a.pdf", "foto.png", "b.pdf", "c.docx"]);
    expect(useOrganize.getState().lists.merge.map((i) => i.path)).toEqual(["a.pdf", "b.pdf"]);
    expect(useMixedDrop.getState().paths).toEqual([]);
    expect(useNav.getState().screen).toBe("merge");
    expect(useImages.getState().items.map((i) => i.path)).toEqual(["foto.png"]);
    expect(useToPdf.getState().items.map((i) => i.path)).toEqual(["c.docx"]);
    expect(useNav.getState().notice).toMatch(/Imágenes a PDF.*Convertir a PDF/);
    useOrganize.getState().reset();
  });

  it("no soportado: aviso", () => {
    handleDrop(["x.exe"]);
    expect(useNav.getState().notice).not.toBeNull();
  });
});
