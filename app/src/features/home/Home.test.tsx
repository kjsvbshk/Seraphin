import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";

vi.mock("../../ipc/native", () => ({ pickPdfs: vi.fn(async () => []), pickFiles: vi.fn(async () => []) }));
vi.mock("../../ipc/client", () => ({
  onJobEvent: vi.fn(async () => () => {}),
  submitJob: vi.fn(async () => "job-new"),
  getCapabilities: vi.fn(),
  refreshEngines: vi.fn(),
  cancelJob: vi.fn(async () => undefined),
  openPath: vi.fn(async () => undefined),
  revealInFolder: vi.fn(async () => undefined),
  openDocument: vi.fn(),
  closeDocument: vi.fn(),
}));

import { cancelJob, openDocument, revealInFolder, submitJob } from "../../ipc/client";
import { pickFiles } from "../../ipc/native";
import { useCapabilities } from "../capabilities/store";
import { JobsPanel } from "../jobs/JobsPanel";
import { useJobs } from "../jobs/store";
import { Home } from "./Home";
import { useNav } from "./nav";
import { TOOLS } from "./tools";

beforeEach(() => {
  localStorage.removeItem("sp-favorite-tools");
  useNav.setState({ screen: "home", notice: null });
  useJobs.getState().reset();
});
afterEach(cleanup);

const filtro = (name: string) =>
  fireEvent.click(within(screen.getByRole("navigation", { name: "Categorías" })).getByRole("button", { name }));
const todas = () => filtro("Todas");
const visibles = () => [...document.querySelectorAll<HTMLElement>("[data-tool]")].map((c) => c.dataset.tool);

describe("Home", () => {
  it("empieza en Principales, con sus seis herramientas, y permite elegir otro filtro", () => {
    render(<Home />);
    const nav = screen.getByRole("navigation", { name: "Categorías" });
    const names = [...nav.querySelectorAll("button")].map((b) => b.textContent);
    expect(names).toEqual(["Principales", "Todas", "Favoritas", "Convertir", "Organizar", "Editar", "Firmar y seguridad", "Comprimir"]);
    expect(screen.getByRole("button", { name: "Principales" })).toHaveAttribute("aria-pressed", "true");
    expect(visibles()).toEqual(["merge", "compress", "edit", "split", "images-to-pdf", "pdf-ocr"]);
    expect(screen.getByText("6 herramientas principales")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Favorita, Unir PDF" })).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(within(nav).getByRole("button", { name: "Organizar" }));
    expect(screen.getByRole("button", { name: "Unir PDF" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "PDF a Word" })).not.toBeInTheDocument();
  });

  it("la estrella pertenece a su tarjeta y marcarla no abre la herramienta", () => {
    render(<Home />);
    todas();
    const card = screen.getByRole("button", { name: "PDF a Word" });
    const star = within(card.parentElement!).getByRole("button", { name: "Favorita, PDF a Word" });
    expect(card).not.toContainElement(star);
    fireEvent.click(star);
    expect(star).toHaveAttribute("aria-pressed", "true");
    expect(useNav.getState().screen).toBe("home");
    expect(screen.getByRole("button", { name: "Favorita, PDF a Excel" })).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(star);
    expect(star).toHaveAttribute("aria-pressed", "false");
  });

  it("guarda solo identificadores de favoritas y permite recuperarlas al volver", () => {
    const first = render(<Home />);
    todas();
    fireEvent.click(screen.getByRole("button", { name: "Favorita, PDF a Word" }));
    expect(JSON.parse(localStorage.getItem("sp-favorite-tools") ?? "[]")).toContain("pdf-to-word");
    first.unmount();
    render(<Home />);
    fireEvent.click(screen.getByRole("button", { name: "Favoritas" }));
    expect(screen.getByRole("button", { name: "PDF a Word" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "PDF a Excel" })).not.toBeInTheDocument();
  });

  it("«Todas» muestra las 5 categorías; «PDF a PDF/A» ya está disponible", () => {
    render(<Home />);
    todas();
    for (const c of ["Convertir", "Organizar", "Editar", "Firmar y seguridad", "Comprimir"]) {
      expect(screen.getByRole("heading", { name: c })).toBeInTheDocument();
    }
    const pdfa = screen.getByRole("button", { name: "PDF a PDF/A" });
    expect(pdfa).toBeEnabled();
    expect(pdfa).not.toHaveTextContent("Pronto");
  });

  it("cada herramienta lleva su icono y una línea que dice qué hace", () => {
    render(<Home />);
    todas();
    const cards = [...document.querySelectorAll<HTMLElement>("[data-tool]")];
    expect(cards).toHaveLength(TOOLS.length);
    for (const card of cards) {
      expect(card.querySelector("svg")).not.toBeNull();
      const described = document.getElementById(card.getAttribute("aria-describedby") ?? "");
      expect(described?.textContent?.length ?? 0, card.dataset.tool).toBeGreaterThan(10);
    }
    expect(screen.getByRole("button", { name: "Unir PDF" })).toHaveAccessibleDescription(/varios archivos/);
  });

  it("el buscador encuentra herramientas de cualquier categoría, sin acentos ni mayúsculas", () => {
    render(<Home />);
    fireEvent.change(screen.getByRole("searchbox", { name: "Buscar una herramienta" }), { target: { value: "paginas" } });
    const found = [...document.querySelectorAll<HTMLElement>("[data-tool]")].map((c) => c.dataset.tool);
    expect(found).toEqual(expect.arrayContaining(["extract-pages", "delete-pages", "page-numbers"]));
    expect(found).not.toContain("pdf-to-word");
    fireEvent.change(screen.getByRole("searchbox", { name: "Buscar una herramienta" }), { target: { value: "zzz" } });
    expect(screen.getByText(/Ninguna herramienta coincide/)).toBeInTheDocument();
  });

  it.each([
    ["Editar PDF", "edit"],
    ["Firmar", "sign"],
    ["Firmar con certificado", "digital-sign"],
    ["PDF a PDF/A", "pdf-to-pdfa"],
    ["Recortar", "crop"],
    ["Rellenar formularios", "forms"],
    ["Redactar", "redact"],
    ["Anotar", "annotate"],
    ["Unir PDF", "merge"],
    ["Dividir PDF", "split"],
    ["Extraer páginas", "extract-pages"],
    ["Borrar páginas", "delete-pages"],
    ["Rotar", "rotate"],
    ["Organizar", "organize"],
    ["Proteger con contraseña", "protect"],
    ["Desbloquear", "unlock"],
    ["Aplanar", "flatten"],
    ["Comprimir PDF", "compress"],
    ["Numerar páginas", "page-numbers"],
    ["Marca de agua", "watermark"],
  ])("«%s» lleva a su pantalla", (nombre, pantalla) => {
    render(<Home />);
    todas();
    const card = screen.getAllByRole("button", { name: nombre }).find((b) => b.dataset.tool);
    fireEvent.click(card!);
    expect(useNav.getState().screen).toBe(pantalla);
  });

  it("una herramienta disponible lleva a su pantalla", () => {
    render(<Home />);
    todas();
    fireEvent.click(screen.getByRole("button", { name: "PDF a PNG" }));
    expect(useNav.getState().screen).toBe("pdf-to-images");
    expect(useNav.getState().imageFormat).toBe("png");
  });

  it("la franja de soltar explica el procesamiento local", () => {
    render(<Home />);
    const zone = screen.getByRole("region", { name: "Zona para soltar archivos" });
    expect(zone).toHaveTextContent(/permanecen en tu equipo/);
  });

  it.each(["el botón", "cualquier punto de la zona"])("elegir archivos con %s hace lo mismo que soltarlos", async (donde) => {
    vi.mocked(pickFiles).mockResolvedValueOnce(["C:/a.jpg"]);
    render(<Home />);
    const zone = screen.getByRole("region", { name: "Zona para soltar archivos" });
    fireEvent.click(donde === "el botón" ? within(zone).getByRole("button", { name: "Seleccionar archivos" }) : zone);
    await vi.waitFor(() => expect(useNav.getState().screen).toBe("images-to-pdf"));
    const { extensions } = vi.mocked(pickFiles).mock.lastCall![0];
    expect(extensions).toEqual(expect.arrayContaining(["pdf", "jpg", "docx"]));
  });

  it("los PDF elegidos se abren en el visor", async () => {
    vi.mocked(openDocument).mockReturnValue(new Promise(() => {}));
    vi.mocked(pickFiles).mockResolvedValueOnce(["C:/a.pdf"]);
    render(<Home />);
    fireEvent.click(screen.getByRole("button", { name: "Seleccionar archivos" }));
    await vi.waitFor(() => expect(useNav.getState().screen).toBe("viewer"));
    expect(openDocument).toHaveBeenCalledWith("C:/a.pdf", undefined);
  });

  it("«PDF con OCR» está disponible y lleva a su pantalla", () => {
    render(<Home />);
    fireEvent.click(screen.getByRole("button", { name: "PDF con OCR" }));
    expect(useNav.getState().screen).toBe("ocr-pdf");
  });

  it("PDF a Excel lleva a «Desde PDF» con Excel preseleccionado", () => {
    render(<Home />);
    todas();
    fireEvent.click(screen.getByRole("button", { name: "PDF a Excel" }));
    expect(useNav.getState().screen).toBe("from-pdf");
    expect(useNav.getState().officeTarget).toBe("xlsx");
  });
});

describe("JobsPanel", () => {
  it("tarea terminada: motor en español, Abrir y Mostrar en carpeta", () => {
    useJobs.getState().register("j1", "Imágenes a PDF");
    useJobs.getState().apply({ kind: "done", id: "j1", outcome: { outputs: ["C:\\o.pdf"], engine: "image", engines: ["image"] } });
    render(<JobsPanel />);
    expect(screen.getByText(/Convertido con Motor de imágenes/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Abrir" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Mostrar en carpeta" }));
    expect(revealInFolder).toHaveBeenCalledWith("C:\\o.pdf");
  });

  it("tarea en curso: barra de progreso y Cancelar", () => {
    useJobs.getState().register("j2", "PDF a JPG");
    useJobs.getState().apply({ kind: "progress", id: "j2", fraction: 0.4, stage: "página 2 de 5" });
    render(<JobsPanel />);
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "40");
    expect(screen.getByText("página 2 de 5")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Cancelar" }));
    expect(cancelJob).toHaveBeenCalledWith("j2");
  });

  it("tarea fallida: mensaje de error en español", () => {
    useJobs.getState().register("j3", "x");
    useJobs.getState().apply({ kind: "failed", id: "j3", error: { code: "io", message: "No se pudo escribir.", detail: null } });
    render(<JobsPanel />);
    expect(screen.getByRole("alert")).toHaveTextContent("No se pudo escribir.");
  });
});

describe("Home y capacidades", () => {
  it("si falta un motor, la herramienta explica el motivo sin perder el foco", () => {
    useCapabilities.setState({ caps: { sources: ["pdf"], targets: ["jpg", "png"], pairs: [
      { from: "pdf", to: "jpg", available: true, engine: "image", reason: null },
      { from: "pdf", to: "png", available: true, engine: "image", reason: null },
    ], engines: [] } });
    render(<Home />);
    todas();
    const tool = document.querySelector<HTMLButtonElement>('[data-tool="images-to-pdf"]');
    expect(tool).toHaveAttribute("aria-disabled", "true");
    expect(tool).toHaveAccessibleDescription(/motor compatible/);
    tool?.focus();
    expect(tool).toHaveFocus();
    tool?.click();
    expect(useNav.getState().screen).toBe("home");
    expect(screen.getByRole("button", { name: "PDF a PNG" })).toBeEnabled();
    useCapabilities.setState({ caps: null });
  });
});

describe("JobsPanel: reintento y motores", () => {
  it("un fallo con spec ofrece Reintentar y reenvía el spec original (sin tocar el motor fijado)", async () => {
    const spec = {
      tool: "convert",
      inputs: ["C:\\a.docx"],
      options: { to: "pdf", engine_mode: "libre_office" },
      output: "next_to_input" as const,
    };
    useJobs.getState().register("f1", "Documento a PDF", undefined, { spec });
    useJobs.getState().apply({ kind: "failed", id: "f1", error: { code: "engine_failed", message: "La conversión falló.", detail: null } });
    render(<JobsPanel />);
    fireEvent.click(screen.getByRole("button", { name: "Reintentar" }));
    await vi.waitFor(() => expect(submitJob).toHaveBeenCalled());
    expect(submitJob).toHaveBeenCalledWith(spec);
  });

  it("muestra el detalle solo cuando Rust lo marca como texto para el usuario", () => {
    useJobs.getState().register("u1", "ZIP a PDF");
    useJobs.getState().apply({
      kind: "failed",
      id: "u1",
      error: {
        code: "unsupported",
        message: "Este formato no está soportado.",
        detail: "El ZIP no contiene archivos compatibles",
        user_detail: true,
      },
    });
    useJobs.getState().register("u2", "Otro");
    useJobs.getState().apply({
      kind: "failed",
      id: "u2",
      error: { code: "engine_failed", message: "La conversión falló.", detail: "soffice terminó con código 1", user_detail: false },
    });
    render(<JobsPanel />);
    expect(screen.getByText("El ZIP no contiene archivos compatibles")).toBeInTheDocument();
    expect(screen.queryByText(/soffice/)).toBeNull();
  });

  it("un archivo con contraseña no ofrece «Reintentar con LibreOffice» aunque fallara Office", () => {
    const spec = { tool: "convert", inputs: ["C:\\a.docx"], options: { to: "pdf", engine_mode: "ms_office" }, output: "next_to_input" as const };
    useJobs.getState().register("p1", "Documento a PDF", undefined, { spec });
    useJobs.getState().apply({
      kind: "failed",
      id: "p1",
      error: { code: "password", message: "El archivo está protegido con contraseña.", detail: null, engine: "ms_office" },
    });
    render(<JobsPanel />);
    expect(screen.queryByRole("button", { name: "Reintentar con LibreOffice" })).toBeNull();
  });

  it("un PDF protegido no ofrece Reintentar (la contraseña no se conserva)", () => {
    const spec = { tool: "convert", inputs: ["C:\\a.pdf"], options: { to: "png" }, output: "next_to_input" as const };
    useJobs.getState().register("f2", "PDF a PNG", undefined, { spec });
    useJobs.getState().apply({ kind: "failed", id: "f2", error: { code: "password", message: "Protegido.", detail: null } });
    render(<JobsPanel />);
    expect(screen.queryByRole("button", { name: "Reintentar" })).toBeNull();
  });

  it("varios motores se listan en plural", () => {
    useJobs.getState().register("m1", "Lote");
    useJobs.getState().apply({ kind: "done", id: "m1", outcome: { outputs: ["C:\\a.pdf", "C:\\b.pdf"], engine: "ms_office", engines: ["ms_office", "libre_office"] } });
    render(<JobsPanel />);
    expect(screen.getByText(/Convertido con Microsoft Office, LibreOffice/)).toBeInTheDocument();
  });
});
