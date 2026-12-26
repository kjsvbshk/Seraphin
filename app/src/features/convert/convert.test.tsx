import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

const picked: string[] = [];
vi.mock("../../ipc/native", () => ({
  pickFiles: vi.fn(async () => picked),
  pickPdfs: vi.fn(async () => []),
  pickTraineddata: vi.fn(async () => null),
}));
vi.mock("../../ipc/client", () => ({
  onJobEvent: vi.fn(async () => () => {}),
  submitJob: vi.fn(async () => "job-new"),
  getCapabilities: vi.fn(),
  refreshEngines: vi.fn(),
  setOfficeAccess: vi.fn(),
  cancelJob: vi.fn(async () => undefined),
  openPath: vi.fn(async () => undefined),
  revealInFolder: vi.fn(async () => undefined),
  ocrLanguages: vi.fn(async () => []),
  importOcrLanguage: vi.fn(),
  removeOcrLanguage: vi.fn(),
}));
vi.mock("./licenses", () => ({ loadLicenses: vi.fn(async () => "Licencia MIT de ejemplo") }));

import { refreshEngines, setOfficeAccess, submitJob } from "../../ipc/client";
import type { Capabilities } from "../../ipc/types";
import { useCapabilities } from "../capabilities/store";
import { useNav } from "../home/nav";
import { JobsPanel } from "../jobs/JobsPanel";
import { useJobs } from "../jobs/store";
import { SettingsScreen } from "./SettingsScreen";
import { ToPdf } from "./ToPdf";
import { useSettings } from "./settings";
import { useToPdf } from "./store";

const caps = (officeAvailability: "disabled" | "ready" | "unlicensed" | "missing"): Capabilities => ({
  sources: ["docx"],
  targets: ["pdf"],
  pairs: [{ from: "docx", to: "pdf", available: true, engine: "libre_office", reason: null }],
  engines: [
    { id: "libre_office", availability: "ready", detail: null },
    { id: "ms_office", availability: officeAvailability, detail: "detalle técnico" },
  ],
});

beforeEach(() => {
  localStorage.clear();
  useNav.setState({ screen: "to-pdf", notice: null, jobsOpen: false });
  useJobs.getState().reset();
  useToPdf.getState().clear();
  useCapabilities.setState({ caps: null });
  useSettings.setState({ engineMode: "auto", timeoutSec: 180 });
  vi.clearAllMocks();
  picked.length = 0;
});
afterEach(cleanup);

describe("JobsPanel: motor y reintento con LibreOffice", () => {
  it("«Convertido con LibreOffice» / «Convertido con Microsoft Office»", () => {
    useJobs.getState().register("a", "a.docx");
    useJobs.getState().apply({ kind: "done", id: "a", outcome: { outputs: ["C:\\a.pdf"], engine: "libre_office", engines: ["libre_office"] } });
    useJobs.getState().register("b", "b.docx");
    useJobs.getState().apply({ kind: "done", id: "b", outcome: { outputs: ["C:\\b.pdf"], engine: "ms_office", engines: ["ms_office"] } });
    render(<JobsPanel />);
    expect(screen.getByText("Convertido con LibreOffice")).toBeInTheDocument();
    expect(screen.getByText("Convertido con Microsoft Office")).toBeInTheDocument();
  });

  it("un fallo de Microsoft Office ofrece «Reintentar con LibreOffice» y reenvía con engine_mode", async () => {
    const spec = { tool: "convert", inputs: ["C:\\a.docx"], options: { to: "pdf", engine_mode: "auto" }, output: "next_to_input" as const };
    useJobs.getState().register("f", "a.docx", undefined, { spec });
    useJobs.getState().apply({ kind: "failed", id: "f", error: { code: "engine_failed", message: "Word falló.", detail: null, engine: "ms_office" } });
    render(<JobsPanel />);
    fireEvent.click(screen.getByRole("button", { name: "Reintentar con LibreOffice" }));
    await waitFor(() => expect(submitJob).toHaveBeenCalled());
    expect(submitJob).toHaveBeenCalledWith({ ...spec, options: { to: "pdf", engine_mode: "libre_office" } });
  });

  it("EngineUnavailable sin motor, pedido ms_office: ofrece reintentar con LibreOffice y explica el motivo", async () => {
    const spec = { tool: "convert", inputs: ["C:\a.docx"], options: { to: "pdf", engine_mode: "ms_office" }, output: "next_to_input" as const };
    useJobs.getState().register("u", "a.docx", undefined, { spec });
    useJobs.getState().apply({ kind: "failed", id: "u", error: { code: "engine_unavailable", message: "Motor no disponible.", detail: null } });
    render(<JobsPanel />);
    expect(screen.getByText("Microsoft Office no tiene una licencia activa. Puedes convertir con LibreOffice.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Reintentar con LibreOffice" }));
    await waitFor(() => expect(submitJob).toHaveBeenCalled());
    expect(submitJob).toHaveBeenCalledWith({ ...spec, options: { to: "pdf", engine_mode: "libre_office" } });
  });

  it("EngineUnavailable sin motor y en modo automático no ofrece el reintento con LibreOffice", () => {
    const spec = { tool: "convert", inputs: ["C:\a.docx"], options: { to: "pdf", engine_mode: "auto" }, output: "next_to_input" as const };
    useJobs.getState().register("v", "a.docx", undefined, { spec });
    useJobs.getState().apply({ kind: "failed", id: "v", error: { code: "engine_unavailable", message: "Motor no disponible.", detail: null } });
    render(<JobsPanel />);
    expect(screen.queryByRole("button", { name: "Reintentar con LibreOffice" })).toBeNull();
  });

  it("un fallo de otro motor no ofrece el reintento con LibreOffice", () => {
    const spec = { tool: "convert", inputs: ["C:\\a.docx"], output: "next_to_input" as const };
    useJobs.getState().register("g", "a.docx", undefined, { spec });
    useJobs.getState().apply({ kind: "failed", id: "g", error: { code: "engine_failed", message: "Falló.", detail: null, engine: "libre_office" } });
    render(<JobsPanel />);
    expect(screen.queryByRole("button", { name: "Reintentar con LibreOffice" })).toBeNull();
  });
});

describe("Ajustes", () => {
  it("Microsoft Office aparece deshabilitado con «Sin licencia activa» si no hay licencia", () => {
    useCapabilities.setState({ caps: caps("unlicensed") });
    render(<SettingsScreen />);
    expect(screen.getByRole("radio", { name: /Microsoft Office/ })).toBeDisabled();
    // Aparece en la opción y en la lista de estado de motores.
    expect(screen.getAllByText("Sin licencia activa").length).toBeGreaterThanOrEqual(2);
    expect(screen.queryByText("detalle técnico")).toBeNull();
    expect(screen.getByRole("radio", { name: "LibreOffice" })).toBeEnabled();
  });

  it("avisa del contenido remoto antes de permitir Office", () => {
    useCapabilities.setState({ caps: caps("ready") });
    render(<SettingsScreen />);
    expect(screen.getByText(/Microsoft Office puede descargar contenido vinculado/)).toBeInTheDocument();
  });

  it("modo ms_office guardado con Office no disponible: avisa bajo la opción", () => {
    useSettings.setState({ engineMode: "ms_office" });
    useCapabilities.setState({ caps: caps("unlicensed") });
    render(<SettingsScreen />);
    expect(screen.getByText(/Las conversiones fallarán hasta que Office tenga licencia/)).toBeInTheDocument();
  });

  it("con permiso y licencia se puede elegir solo para esta sesión", () => {
    useCapabilities.setState({ caps: caps("ready") });
    render(<SettingsScreen />);
    fireEvent.click(screen.getByRole("radio", { name: "Microsoft Office" }));
    expect(useSettings.getState().engineMode).toBe("ms_office");
    expect(JSON.parse(localStorage.getItem("sp-settings") ?? "{}")).toMatchObject({ engineMode: "auto" });
  });

  it("activa Office solo tras consentimiento y al revocarlo restaura automático", async () => {
    useCapabilities.setState({ caps: caps("disabled") });
    vi.mocked(setOfficeAccess).mockResolvedValueOnce(caps("ready")).mockResolvedValueOnce(caps("disabled"));
    render(<SettingsScreen />);
    const choice = screen.getByRole("radio", { name: /Microsoft Office/ });
    expect(choice).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: /Permitir Office/ }));
    await waitFor(() => expect(choice).toBeEnabled());
    fireEvent.click(choice);
    fireEvent.click(screen.getByRole("button", { name: /Desactivar Microsoft Office/ }));
    await waitFor(() => expect(choice).toBeDisabled());
    expect(useSettings.getState().engineMode).toBe("auto");
    expect(vi.mocked(setOfficeAccess).mock.calls).toEqual([[true], [false]]);
  });

  it("ignora una detección anterior si se ha revocado el permiso de Office", async () => {
    let complete!: (result: Capabilities) => void;
    vi.mocked(refreshEngines).mockReturnValueOnce(new Promise((resolve) => (complete = resolve)));
    const pending = useCapabilities.getState().refresh();
    vi.mocked(setOfficeAccess).mockResolvedValueOnce(caps("disabled"));
    await useCapabilities.getState().allowOffice(false);
    complete(caps("ready"));
    await pending;
    expect(useCapabilities.getState().caps).toEqual(caps("disabled"));
  });

  it("«Volver a detectar» muestra carga y luego el estado nuevo", async () => {
    useCapabilities.setState({ caps: caps("missing") });
    let done!: (c: Capabilities) => void;
    vi.mocked(refreshEngines).mockReturnValueOnce(new Promise((r) => (done = r)));
    render(<SettingsScreen />);
    fireEvent.click(screen.getByRole("button", { name: "Volver a detectar" }));
    expect(screen.getByRole("button", { name: "Detectando…" })).toBeDisabled();
    done(caps("ready"));
    await waitFor(() => expect(screen.getByRole("button", { name: "Volver a detectar" })).toBeEnabled());
    expect(screen.getByRole("radio", { name: "Microsoft Office" })).toBeEnabled();
  });

  it("si la detección falla muestra un error", async () => {
    vi.mocked(refreshEngines).mockRejectedValueOnce(new Error("x"));
    render(<SettingsScreen />);
    fireEvent.click(screen.getByRole("button", { name: "Volver a detectar" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("No se pudieron detectar los motores.");
  });

  it("el tiempo límite válido se guarda y el inválido avisa", () => {
    render(<SettingsScreen />);
    const input = screen.getByLabelText("Tiempo límite por archivo (con OCR, por página)");
    fireEvent.change(input, { target: { value: "300" } });
    expect(useSettings.getState().timeoutSec).toBe(300);
    fireEvent.change(input, { target: { value: "5" } });
    expect(screen.getByRole("alert")).toHaveTextContent("entre 30 y 1800");
    expect(useSettings.getState().timeoutSec).toBe(300);
    fireEvent.blur(input);
    expect(useSettings.getState().timeoutSec).toBe(30);
  });

  it("«Licencias de terceros» muestra el texto dentro de la app", async () => {
    render(<SettingsScreen />);
    fireEvent.click(screen.getByRole("button", { name: "Licencias de terceros" }));
    expect(await screen.findByText("Licencia MIT de ejemplo")).toBeInTheDocument();
  });
});

describe("Convertir a PDF", () => {
  it("sin archivos: estado vacío y Convertir deshabilitado", () => {
    render(<ToPdf />);
    expect(screen.getByText(/Todavía no hay archivos/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Convertir" })).toBeDisabled();
  });

  it("lista los archivos con su formato, permite quitarlos y envía una tarea por archivo con el motor y el límite", async () => {
    useSettings.setState({ engineMode: "libre_office", timeoutSec: 240 });
    useToPdf.getState().add(["C:\\a.docx", "C:\\b.xlsx", "C:\\a.docx", "C:\\c.pptx"]);
    render(<ToPdf />);
    expect(screen.getAllByRole("listitem")).toHaveLength(3);
    expect(screen.getByText("docx")).toBeInTheDocument();
    expect(screen.getByText("xlsx")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Quitar b.xlsx" }));
    expect(screen.getAllByRole("listitem")).toHaveLength(2);
    fireEvent.click(screen.getByRole("button", { name: "Convertir" }));
    await waitFor(() => expect(submitJob).toHaveBeenCalledTimes(2));
    expect(submitJob).toHaveBeenCalledWith({
      tool: "convert",
      inputs: ["C:\\a.docx"],
      options: { to: "pdf", engine_mode: "libre_office", timeout_sec: 240 },
      output: "next_to_input",
    });
    await waitFor(() => expect(useToPdf.getState().items).toHaveLength(0));
    expect(useNav.getState().jobsOpen).toBe(true);
  });

  it("un archivo de formato no admitido se marca y no se envía", () => {
    useToPdf.getState().add(["C:\\x.exe"]);
    render(<ToPdf />);
    expect(screen.getByText("Formato no admitido")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Convertir" })).toBeDisabled();
  });

  it("si ningún motor convierte a PDF lo explica y remite a Ajustes", () => {
    useCapabilities.setState({ caps: { sources: [], targets: [], pairs: [], engines: [] } });
    render(<ToPdf />);
    expect(screen.getByRole("button", { name: "Añadir archivos" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Revisa Ajustes" }));
    expect(useNav.getState().screen).toBe("settings");
  });

  it("si Rust rechaza la tarea avisa y conserva el archivo", async () => {
    vi.mocked(submitJob).mockRejectedValueOnce(new Error("No se pudo."));
    useToPdf.getState().add(["C:\\a.docx"]);
    render(<ToPdf />);
    fireEvent.click(screen.getByRole("button", { name: "Convertir" }));
    await waitFor(() => expect(useNav.getState().notice).toBe("No se pudo."));
    expect(useToPdf.getState().items).toHaveLength(1);
  });

  it("no abre el PDF resultante si el usuario ya salió de la pantalla", async () => {
    useToPdf.getState().add(["C:\a.docx"]);
    render(<ToPdf />);
    fireEvent.click(screen.getByRole("button", { name: "Convertir" }));
    await waitFor(() => expect(submitJob).toHaveBeenCalled());
    useNav.setState({ screen: "home" });
    useJobs.getState().apply({ kind: "done", id: "job-new", outcome: { outputs: ["C:\a.pdf"], engine: "libre_office", engines: ["libre_office"] } });
    expect(useNav.getState().screen).toBe("home");
  });

  it("«Añadir archivos» agrega lo elegido en el selector", async () => {
    picked.push("C:\\z.odt");
    render(<ToPdf />);
    fireEvent.click(screen.getByRole("button", { name: "Añadir archivos" }));
    await waitFor(() => expect(useToPdf.getState().items.map((i) => i.path)).toEqual(["C:\\z.odt"]));
  });
});
