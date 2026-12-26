import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";

vi.mock("./ipc/native", () => ({
  pickPdfs: vi.fn(async () => []),
  onFileDrop: vi.fn(async () => () => {}),
}));
vi.mock("./ipc/client", () => ({
  onJobEvent: vi.fn(async () => () => {}),
  submitJob: vi.fn(),
  cancelJob: vi.fn(),
  openPath: vi.fn(),
  revealInFolder: vi.fn(),
  openDocument: vi.fn(() => new Promise(() => {})),
  closeDocument: vi.fn(),
  imageThumbnail: vi.fn(),
  onOpenFiles: vi.fn(async () => () => {}),
  onOpenNotice: vi.fn(async () => () => {}),
  onCloseRequested: vi.fn(async () => () => {}),
  setUnsavedChanges: vi.fn(async () => undefined),
  closeDiscardingChanges: vi.fn(async () => undefined),
  takePendingFiles: vi.fn(async () => ({ files: [], notices: [] })),
  sessionCurrent: vi.fn(async () => null),
  getCapabilities: vi.fn(async () => ({ sources: [], targets: [], pairs: [], engines: [] })),
}));

import App from "./App";
import { useNav } from "./features/home/nav";
import { useViewer } from "./features/viewer/store";

beforeEach(() => {
  // jsdom no tiene lienzo (Firmar lo pide para dibujar).
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  useNav.setState({ screen: "home", notice: null, jobsOpen: false });
  useViewer.getState().reset();
});
afterEach(cleanup);

describe("App", () => {
  it("sin pestañas no hay botón Documentos", () => {
    render(<App />);
    expect(screen.queryByRole("button", { name: /Documentos/ })).toBeNull();
  });

  it.each([
    ["merge", "Unir PDF"],
    ["split", "Dividir PDF"],
    ["extract-pages", "Extraer páginas"],
    ["delete-pages", "Borrar páginas"],
    ["rotate", "Rotar PDF"],
    ["organize", "Organizar PDF"],
    ["protect", "Proteger PDF"],
    ["unlock", "Desbloquear PDF"],
    ["flatten", "Aplanar PDF"],
    ["compress", "Comprimir PDF"],
    ["page-numbers", "Numerar páginas"],
    ["watermark", "Añadir marca de agua"],
    ["edit", "Guardar copia"],
    ["sign", "Firmar PDF"],
    ["crop", "Recortar PDF"],
    ["forms", "Rellenar formulario"],
    ["redact", "Redactar PDF"],
    ["annotate", "Anotar PDF"],
    ["pdf-to-pdfa", "Convertir a PDF/A"],
    ["digital-sign", "Firmar con certificado"],
  ] as const)("la pantalla %s se muestra con su botón principal", (pantalla, boton) => {
    useNav.setState({ screen: pantalla });
    render(<App />);
    expect(screen.getByRole("button", { name: boton })).toBeDisabled();
  });

  it("el tema se cambia en Ajustes y se guarda", () => {
    useNav.setState({ screen: "settings" });
    render(<App />);
    fireEvent.click(screen.getByRole("radio", { name: "Claro" }));
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(localStorage.getItem("sp-theme")).toBe("light");
    fireEvent.click(screen.getByRole("radio", { name: "Oscuro" }));
    expect(document.documentElement.dataset.theme).toBeUndefined();
    expect(localStorage.getItem("sp-theme")).toBe("dark");
  });

  it("notice_clears_on_navigation", () => {
    render(<App />);
    act(() => useNav.getState().setNotice("Algo pasó."));
    expect(screen.getByText("Algo pasó.")).toBeInTheDocument();
    // En la misma pantalla no se cierra.
    act(() => useNav.getState().go("home"));
    expect(screen.getByText("Algo pasó.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Ajustes" }));
    expect(screen.queryByText("Algo pasó.")).toBeNull();
  });

  it("el aviso ocupa su propio sitio: no flota sobre la pantalla", () => {
    useNav.setState({ screen: "compress" });
    render(<App />);
    act(() => useNav.getState().setNotice("Algo pasó."));
    const aviso = screen.getByText("Algo pasó.").closest('[role="alert"]');
    expect(aviso?.className).not.toMatch(/\b(fixed|absolute)\b/);
  });

  it("con pestañas abiertas, Documentos vuelve al visor desde cualquier pantalla", () => {
    void useViewer.getState().openPath(String.raw`C:\a.pdf`);
    useNav.setState({ screen: "images-to-pdf" });
    render(<App />);
    const btn = screen.getByRole("button", { name: "Documentos (1)" });
    expect(btn).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(btn);
    expect(useNav.getState().screen).toBe("viewer");
    expect(screen.getByRole("button", { name: "Documentos (1)" })).toHaveAttribute("aria-pressed", "true");
  });
});
