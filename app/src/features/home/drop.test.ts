import { beforeEach, describe, expect, it, vi } from "vitest";

const openPath = vi.fn();
vi.mock("../../ipc/client", () => ({ imageThumbnail: vi.fn(async () => "none") }));
vi.mock("../viewer/store", () => ({
  useViewer: { getState: () => ({ openPath }) },
  pathKey: (p: string) => p.toLowerCase(),
}));

import { useImages } from "../images/store";
import { handleDrop } from "./drop";
import { useNav } from "./nav";

beforeEach(() => {
  openPath.mockReset();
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

  it("no soportado: aviso", () => {
    handleDrop(["x.exe"]);
    expect(useNav.getState().notice).not.toBeNull();
  });
});
