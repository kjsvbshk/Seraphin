import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";

let handler: ((e: unknown) => void) | undefined;
let nextId = 0;
vi.mock("../../ipc/native", () => ({
  pickPdfs: vi.fn(async () => []),
  pickFolder: vi.fn(async () => null),
  pickTraineddata: vi.fn(async () => null),
}));
vi.mock("../../ipc/client", () => ({
  onJobEvent: vi.fn(async (h: (e: unknown) => void) => {
    handler = h;
    return () => {};
  }),
  submitJob: vi.fn(async () => `job-${++nextId}`),
  openPath: vi.fn(async () => undefined),
  revealInFolder: vi.fn(async () => undefined),
  textStatus: vi.fn(),
  ocrLanguages: vi.fn(),
  importOcrLanguage: vi.fn(),
  removeOcrLanguage: vi.fn(),
}));

import { ocrLanguages, openPath, submitJob, textStatus } from "../../ipc/client";
import { pickFolder } from "../../ipc/native";
import { useCapabilities } from "../capabilities/store";
import { useNav } from "../home/nav";
import { useSettings } from "../convert/settings";
import { useJobs } from "../jobs/store";
import { OcrPdf } from "./OcrPdf";
import { useOcrLanguages } from "./store";
import { OCR_PROTECTED } from "./useTextStatus";

const PDF = String.raw`C:\docs\escaneo.pdf`;

beforeEach(() => {
  nextId = 0;
  vi.mocked(submitJob).mockClear();
  vi.mocked(openPath).mockClear();
  vi.mocked(textStatus).mockReset().mockResolvedValue({ page_count: 3, pages_without_text: [0, 1, 2], protected: false });
  vi.mocked(ocrLanguages).mockReset().mockResolvedValue([
    { code: "spa", name: "Español", source: "bundled" },
    { code: "eng", name: "Inglés", source: "bundled" },
    { code: "fra", name: "Francés", source: "user" },
  ]);
  useOcrLanguages.setState({ languages: null, loading: false, failed: false });
  useCapabilities.setState({
    caps: { sources: ["pdf"], targets: ["pdf"], pairs: [], engines: [{ id: "tesseract", availability: "ready", detail: null }] },
  });
  useJobs.getState().reset();
  useSettings.setState({ engineMode: "auto", timeoutSec: 240, ocrLangs: ["spa", "eng"] });
  useNav.setState({ screen: "ocr-pdf", pdfForOcr: PDF, notice: null, jobsOpen: false });
});
afterEach(cleanup);

async function run() {
  const button = await screen.findByRole("button", { name: "Hacer OCR" });
  await act(async () => {
    fireEvent.click(button);
  });
}

describe("OcrPdf", () => {
  it("sin motor de OCR listo: «OCR no disponible» y el botón deshabilitado", async () => {
    useCapabilities.setState({
      caps: { sources: ["pdf"], targets: ["pdf"], pairs: [], engines: [{ id: "tesseract", availability: "missing", detail: null }] },
    });
    render(<OcrPdf />);
    expect(screen.getByText("OCR no disponible")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Hacer OCR" })).toHaveAccessibleDescription("OCR no disponible");
    expect(screen.getByRole("button", { name: "Hacer OCR" })).toBeDisabled();
    await act(async () => undefined);
    expect(submitJob).not.toHaveBeenCalled();
  });

  it("sin capacidades cargadas tampoco se puede hacer OCR", () => {
    useCapabilities.setState({ caps: null });
    render(<OcrPdf />);
    expect(screen.getByText("OCR no disponible")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Hacer OCR" })).toBeDisabled();
  });

  it("mientras se comprueba el texto del PDF, «Hacer OCR» está habilitado", () => {
    vi.mocked(textStatus).mockReturnValue(new Promise(() => undefined));
    render(<OcrPdf />);
    expect(screen.getByRole("button", { name: "Hacer OCR" })).toBeEnabled();
  });

  it("estado vacío: pide un PDF y el botón está deshabilitado", async () => {
    useNav.setState({ pdfForOcr: null });
    render(<OcrPdf />);
    expect(screen.getByText(/Suelta un PDF/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Hacer OCR" })).toBeDisabled();
    expect(textStatus).not.toHaveBeenCalled();
  });

  it("indica cuántas páginas no tienen texto", async () => {
    render(<OcrPdf />);
    expect(await screen.findByText("3 de 3 páginas no tienen texto.")).toBeInTheDocument();
  });

  it("envía tool convert con to pdf, los idiomas elegidos y el tiempo límite de Ajustes", async () => {
    render(<OcrPdf />);
    await run();
    expect(submitJob).toHaveBeenCalledWith({
      tool: "convert",
      inputs: [PDF],
      options: { to: "pdf", ocr_langs: ["spa", "eng"], timeout_sec: 240 },
      output: "next_to_input",
    });
    expect(useNav.getState().jobsOpen).toBe(true);
  });

  it("elegir otro idioma cambia lo que se envía y se guarda en Ajustes", async () => {
    render(<OcrPdf />);
    fireEvent.click(await screen.findByRole("checkbox", { name: "Francés" }));
    expect(useSettings.getState().ocrLangs).toEqual(["spa", "eng", "fra"]);
    await run();
    expect(vi.mocked(submitJob).mock.calls[0][0].options).toMatchObject({ ocr_langs: ["spa", "eng", "fra"] });
  });

  it("usa la carpeta de salida elegida", async () => {
    vi.mocked(pickFolder).mockResolvedValueOnce(String.raw`C:\salida`);
    render(<OcrPdf />);
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Elegir carpeta…" }));
    });
    await run();
    expect(vi.mocked(submitJob).mock.calls[0][0].output).toEqual({ folder: String.raw`C:\salida` });
  });

  it("en curso: muestra progreso", async () => {
    render(<OcrPdf />);
    await run();
    act(() => handler?.({ kind: "progress", id: "job-1", fraction: 0.4, stage: "OCR página 2 de 5" }));
    expect(screen.getByRole("status")).toHaveTextContent(/OCR página 2 de 5/);
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "40");
  });

  it("éxito: muestra avisos y «Abrir» abre el resultado", async () => {
    render(<OcrPdf />);
    await run();
    act(() =>
      handler?.({
        kind: "done",
        id: "job-1",
        outcome: {
          outputs: [String.raw`C:\docs\escaneo-ocr.pdf`],
          engine: "tesseract",
          engines: ["tesseract"],
          notices: ["El OCR leyó con poca seguridad; revisa el resultado."],
        },
      }),
    );
    expect(screen.getByText("El OCR leyó con poca seguridad; revisa el resultado.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Abrir" }));
    expect(openPath).toHaveBeenCalledWith(String.raw`C:\docs\escaneo-ocr.pdf`);
  });

  it("error: lo muestra con su motivo y permite reintentar", async () => {
    render(<OcrPdf />);
    await run();
    act(() =>
      handler?.({ kind: "failed", id: "job-1", error: { code: "engine_failed", message: "Falló el OCR.", detail: null } }),
    );
    expect(screen.getByRole("alert")).toHaveTextContent("Falló el OCR.");
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Reintentar" }));
    });
    expect(vi.mocked(submitJob).mock.calls[1][0].options).toMatchObject({ to: "pdf", ocr_langs: ["spa", "eng"] });
  });

  it("cancelado: lo dice", async () => {
    render(<OcrPdf />);
    await run();
    act(() => handler?.({ kind: "cancelled", id: "job-1" }));
    expect(screen.getByText("OCR cancelado.")).toBeInTheDocument();
  });

  it("PDF protegido: rechaza sin pedir contraseña, con el mensaje claro y sin enviar nada", async () => {
    vi.mocked(textStatus).mockRejectedValue({ code: "password", message: "Protegido.", detail: null });
    render(<OcrPdf />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "El PDF está protegido con contraseña: quítasela primero con «Desbloquear».",
    );
    expect(screen.queryByLabelText("Introduce la contraseña")).toBeNull();
    expect(screen.getByRole("button", { name: "Hacer OCR" })).toBeDisabled();
    expect(submitJob).not.toHaveBeenCalled();
  });

  it("PDF solo-propietario: se trata como protegido aunque se pueda analizar", async () => {
    vi.mocked(textStatus).mockResolvedValue({ page_count: 2, pages_without_text: [], protected: true });
    render(<OcrPdf />);
    expect(await screen.findByRole("alert")).toHaveTextContent(OCR_PROTECTED);
    expect(screen.queryByText("Este PDF ya tiene texto: no necesita OCR.")).toBeNull();
    expect(screen.getByRole("button", { name: "Hacer OCR" })).toBeDisabled();
    expect(submitJob).not.toHaveBeenCalled();
  });

  it("si Rust rechaza el PDF protegido al convertir, muestra el mensaje sin pedir contraseña", async () => {
    render(<OcrPdf />);
    await run();
    act(() =>
      handler?.({
        kind: "failed",
        id: "job-1",
        error: {
          code: "unsupported",
          message: "No se puede.",
          detail: "El PDF está protegido con contraseña: quítasela primero con «Desbloquear».",
          user_detail: true,
        },
      }),
    );
    expect(screen.getByRole("alert")).toHaveTextContent("primero con «Desbloquear»");
    expect(screen.getByRole("alert")).not.toHaveTextContent("No se puede.");
    expect(screen.queryByLabelText("Introduce la contraseña")).toBeNull();
    expect(screen.queryByRole("button", { name: "Reintentar" })).toBeNull();
  });

  it("PDF que ya tiene texto: lo avisa y no ofrece hacer OCR", async () => {
    vi.mocked(textStatus).mockResolvedValue({ page_count: 2, pages_without_text: [], protected: false });
    render(<OcrPdf />);
    expect(await screen.findByText("Este PDF ya tiene texto: no necesita OCR.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Hacer OCR" })).toBeDisabled();
  });

  it("PDF mixto: dice cuántas páginas se leerán", async () => {
    vi.mocked(textStatus).mockResolvedValue({ page_count: 5, pages_without_text: [1, 3], protected: false });
    render(<OcrPdf />);
    expect(await screen.findByText("2 de 5 páginas no tienen texto.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Hacer OCR" })).toBeEnabled();
  });

  it("si no se puede comprobar el texto, no bloquea: el OCR decide", async () => {
    vi.mocked(textStatus).mockRejectedValue({ code: "corrupt_pdf", message: "Dañado.", detail: null });
    render(<OcrPdf />);
    await run();
    expect(submitJob).toHaveBeenCalledTimes(1);
  });
});
