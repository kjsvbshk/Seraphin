import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";

vi.mock("../../ipc/native", () => ({ pickPdfs: vi.fn(async () => []) }));
vi.mock("../../ipc/client", () => {
  class SpError extends Error {
    code = "io";
  }
  return {
    SpError,
    openDocument: vi.fn(async () => ({ doc_id: "d-tool", name: "informe.pdf", page_count: 2, pages: [[595, 842], [595, 842]] })),
    closeDocument: vi.fn(async () => undefined),
    pageUrl: (doc: string, page: number) => `page://${doc}/${page}`,
    pageText: vi.fn(async () => ({ lines: [] })),
    imageUrl: (p: string) => p,
  };
});

import { openDocument } from "../../ipc/client";
import { useNav } from "../home/nav";
import { useOrganize } from "../organize/store";
import { Viewer } from "./Viewer";
import { useViewer, type Tab } from "./store";

const TAB: Tab = {
  id: "t1",
  path: "C:\docs\informe.pdf",
  name: "informe.pdf",
  status: "ready",
  doc: { doc_id: "d1", name: "informe.pdf", page_count: 3, pages: [[595, 842], [595, 842], [595, 842]] },
  zoom: "fit",
  page: 0,
};

beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  vi.mocked(openDocument).mockClear();
  useNav.setState({ screen: "viewer", notice: null });
  useOrganize.getState().reset();
  useViewer.setState({ tabs: [TAB], activeId: "t1" });
});
afterEach(cleanup);

const panel = () => screen.getByRole("complementary", { name: "Qué quieres hacer" });

describe("Visor con herramientas", () => {
  it("ofrece lo que se puede hacer con el PDF abierto, y solo eso", () => {
    render(<Viewer />);
    for (const name of ["Comprimir PDF", "Unir PDF", "Editar PDF", "Firmar", "PDF a Word", "Proteger con contraseña"]) {
      expect(within(panel()).getByRole("button", { name })).toBeInTheDocument();
    }
    // Lo que no parte de un PDF, y el propio visor, no tienen sentido aquí.
    expect(within(panel()).queryByRole("button", { name: "Imágenes a PDF" })).not.toBeInTheDocument();
    expect(within(panel()).queryByRole("button", { name: "Ver PDF" })).not.toBeInTheDocument();
  });

  it("elegir una herramienta la abre con ese PDF ya cargado", async () => {
    render(<Viewer />);
    fireEvent.click(within(panel()).getByRole("button", { name: "Comprimir PDF" }));
    expect(useNav.getState().screen).toBe("compress");
    expect(useOrganize.getState().lists.compress.map((i) => i.path)).toEqual([TAB.path]);
    await waitFor(() => expect(openDocument).toHaveBeenCalledWith(TAB.path, undefined));
  });

  it("la contraseña ya escrita viaja con el archivo: no se pide dos veces", async () => {
    useViewer.setState({ tabs: [{ ...TAB, password: "s3creta" }], activeId: "t1" });
    render(<Viewer />);
    fireEvent.click(within(panel()).getByRole("button", { name: "Rotar" }));
    await waitFor(() => expect(openDocument).toHaveBeenCalledWith(TAB.path, "s3creta"));
    await waitFor(() => expect(useOrganize.getState().lists.rotate[0]?.status).toBe("ready"));
  });

  it("las conversiones desde PDF reciben el archivo", () => {
    render(<Viewer />);
    fireEvent.click(within(panel()).getByRole("button", { name: "PDF a Excel" }));
    expect(useNav.getState().screen).toBe("from-pdf");
    expect(useNav.getState().officeTarget).toBe("xlsx");
    expect(useNav.getState().pdfForOffice).toBe(TAB.path);
  });

  it("el buscador filtra el panel", () => {
    render(<Viewer />);
    fireEvent.change(within(panel()).getByRole("searchbox", { name: "Buscar una herramienta" }), { target: { value: "firm" } });
    expect(within(panel()).getByRole("button", { name: "Firmar" })).toBeInTheDocument();
    expect(within(panel()).queryByRole("button", { name: "Comprimir PDF" })).not.toBeInTheDocument();
  });

  it("tiene miniaturas, y el panel se puede plegar", () => {
    render(<Viewer />);
    expect(within(screen.getByRole("navigation", { name: "Páginas" })).getAllByRole("button")).toHaveLength(3);
    fireEvent.click(screen.getByRole("button", { name: "Herramientas" }));
    expect(screen.queryByRole("complementary", { name: "Qué quieres hacer" })).not.toBeInTheDocument();
  });

  it("mientras el PDF no está abierto no hay panel", () => {
    useViewer.setState({ tabs: [{ ...TAB, status: "loading", doc: undefined }], activeId: "t1" });
    render(<Viewer />);
    expect(screen.queryByRole("complementary", { name: "Qué quieres hacer" })).not.toBeInTheDocument();
  });
});
