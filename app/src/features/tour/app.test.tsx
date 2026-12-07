import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";

vi.mock("../../ipc/native", () => ({
  pickPdfs: vi.fn(async () => []),
  onFileDrop: vi.fn(async () => () => {}),
}));
vi.mock("../../ipc/client", () => ({
  onJobEvent: vi.fn(async () => () => {}),
  submitJob: vi.fn(),
  cancelJob: vi.fn(),
  openPath: vi.fn(),
  revealInFolder: vi.fn(),
  openDocument: vi.fn(() => new Promise(() => {})),
  closeDocument: vi.fn(async () => undefined),
  imageThumbnail: vi.fn(),
  pageUrl: (doc: string, page: number) => `page://${doc}/${page}`,
  pageText: vi.fn(async () => ({ lines: [] })),
  onOpenFiles: vi.fn(async () => () => {}),
  onOpenNotice: vi.fn(async () => () => {}),
  onCloseRequested: vi.fn(async () => () => {}),
  setUnsavedChanges: vi.fn(async () => undefined),
  closeDiscardingChanges: vi.fn(async () => undefined),
  takePendingFiles: vi.fn(async () => ({ files: [], notices: [] })),
  getCapabilities: vi.fn(async () => ({ sources: [], targets: [], pairs: [], engines: [] })),
}));

import App from "../../App";
import { useNav, type Screen } from "../home/nav";
import { useStartup } from "../splash/startup";
import { useViewer } from "../viewer/store";
import { selectorOf, useTour } from "./store";
import { tourFor } from "./tours";

beforeEach(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  localStorage.clear();
  useTour.getState().reset();
  useStartup.setState({ ready: false, shown: false });
  useNav.setState({ screen: "home", notice: null, jobsOpen: false });
  useViewer.getState().reset();
});
afterEach(cleanup);

const SCREENS: Screen[] = [
  "home",
  "merge",
  "split",
  "extract-pages",
  "delete-pages",
  "rotate",
  "organize",
  "protect",
  "unlock",
  "flatten",
  "compress",
  "page-numbers",
  "watermark",
  "crop",
  "forms",
  "pdf-to-pdfa",
  "digital-sign",
  "sign",
  "redact",
  "annotate",
  "edit",
  "images-to-pdf",
  "pdf-to-images",
  "from-pdf",
  "ocr-pdf",
  "to-pdf",
];

describe("Guías en la app", () => {
  it.each(SCREENS)("la guía de «%s» existe y cada paso obligatorio encuentra su zona", (name) => {
    useNav.setState({ screen: name });
    render(<App />);
    const tour = tourFor(name);
    expect(tour).not.toBeNull();
    expect(tour?.steps.length ?? 0).toBeGreaterThanOrEqual(4);
    for (const step of tour?.steps ?? []) {
      expect(step.text.length, step.title).toBeGreaterThan(20);
      if (step.target && !step.optional) {
        expect(document.querySelector(selectorOf(step.target)), `${name}: ${step.target}`).not.toBeNull();
      }
    }
  });

  it("el visor con un PDF abierto tiene su guía, con el panel de herramientas", () => {
    useViewer.setState({
      tabs: [
        {
          id: "t1",
          path: "C:\a.pdf",
          name: "a.pdf",
          status: "ready",
          doc: { doc_id: "d1", name: "a.pdf", page_count: 1, pages: [[595, 842]] },
          zoom: "fit",
          page: 0,
        },
      ],
      activeId: "t1",
    });
    useNav.setState({ screen: "viewer" });
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "Guía" }));
    const titles: string[] = [];
    for (let i = 0; i < 6 && screen.queryByRole("dialog"); i++) {
      titles.push(within(screen.getByRole("dialog")).getByRole("heading").textContent ?? "");
      fireEvent.keyDown(screen.getByRole("dialog"), { key: "ArrowRight" });
    }
    expect(titles).toEqual(["Tus documentos abiertos", "Documento", "Páginas", "Qué quieres hacer"]);
  });

  it("«Guía» enseña la de la pantalla en la que se está", () => {
    useTour.getState().dismiss("compress");
    useNav.setState({ screen: "compress" });
    render(<App />);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Guía" }));
    expect(screen.getByRole("dialog", { name: "Comprimir" })).toBeInTheDocument();
  });

  it("la primera vez, al acabar la animación de inicio, sale sola la guía general; después ya no", () => {
    const view = render(<App />);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    act(() => useStartup.setState({ shown: true }));
    expect(screen.getByRole("dialog", { name: "Bienvenido a Seraphin PDF" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Saltar guía" }));
    view.unmount();
    render(<App />);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("si la app arranca abriendo un PDF, la guía general no se cruza", () => {
    useNav.setState({ screen: "compress" });
    render(<App />);
    act(() => useStartup.setState({ shown: true }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("la primera vez en una herramienta se ofrece su guía, sin abrirla sola", () => {
    useNav.setState({ screen: "merge" });
    render(<App />);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Ver la guía" }));
    expect(screen.getByRole("dialog", { name: "Unir" })).toBeInTheDocument();
  });

  it("Ajustes no tiene guía: el botón queda apagado", () => {
    useNav.setState({ screen: "settings" });
    render(<App />);
    expect(screen.getByRole("button", { name: "Guía" })).toBeDisabled();
  });
});
