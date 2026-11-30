import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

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
import type { Capabilities, TextStatus } from "../../ipc/types";
import { useCapabilities } from "../capabilities/store";
import { useNav } from "../home/nav";
import { useOcrLanguages } from "../ocr/store";
import { OCR_PROTECTED } from "../ocr/useTextStatus";
import { retry } from "../jobs/run";
import { useJobs } from "../jobs/store";
import { FromPdf } from "./FromPdf";
import { useSettings } from "./settings";

const PDF = String.raw`C:\docs\informe.pdf`;
const caps = (office: "ready" | "missing", tesseract?: "ready" | "missing"): Capabilities => ({
  sources: ["pdf"],
  targets: ["docx", "xlsx", "pptx"],
  pairs: [],
  engines: [
    { id: "ms_office", availability: office, detail: null },
    ...(tesseract ? [{ id: "tesseract", availability: tesseract, detail: null }] : []),
  ],
});

beforeEach(() => {
  nextId = 0;
  vi.mocked(submitJob).mockClear();
  vi.mocked(openPath).mockClear();
  useJobs.getState().reset();
  vi.mocked(textStatus).mockReset().mockResolvedValue({ page_count: 2, pages_without_text: [], protected: false });
  vi.mocked(ocrLanguages).mockReset().mockResolvedValue([
    { code: "spa", name: "Español", source: "bundled" },
    { code: "eng", name: "Inglés", source: "bundled" },
  ]);
  useOcrLanguages.setState({ languages: null, loading: false, failed: false });
  useSettings.setState({ engineMode: "ms_office", timeoutSec: 240, ocrLangs: ["spa", "eng"] });
  useCapabilities.setState({ caps: caps("ready") });
  useNav.setState({ screen: "from-pdf", officeTarget: "docx", pdfForOffice: PDF, notice: null, jobsOpen: false });
});
afterEach(cleanup);

/**
 * Espera a que termine el análisis del texto, no solo a que se pida: la respuesta (o el rechazo)
 * del simulacro se procesa en otra vuelta y, con la máquina cargada, el render que cambia
 * «Analizando…» por «Convertir» puede llegar después de que `waitFor` ya diera por bueno que
 * `textStatus` se llamó.
 */
async function analysed() {
  await waitFor(() => expect(textStatus).toHaveBeenCalled());
  await screen.findByRole("button", { name: "Convertir" });
}

async function convert() {
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Convertir" }));
  });
}

describe("FromPdf", () => {
  it("estado vacío: pide un PDF y Convertir está deshabilitado", () => {
    useNav.setState({ pdfForOffice: null });
    render(<FromPdf />);
    expect(screen.getByText(/Suelta un PDF/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Convertir" })).toBeDisabled();
  });

  it("el Segmented ofrece solo Word, Excel y PowerPoint, con el destino preseleccionado", () => {
    useNav.setState({ officeTarget: "xlsx" });
    render(<FromPdf />);
    const radios = screen.getAllByRole("radio").map((r) => r.textContent);
    expect(radios).toEqual(["Word", "Excel", "PowerPoint"]);
    expect(screen.getByRole("radio", { name: "Excel" })).toHaveAttribute("aria-checked", "true");
  });

  it("sin motor de OCR listo, «Usar OCR» está deshabilitado con «OCR no disponible»", () => {
    render(<FromPdf />);
    expect(screen.getByRole("switch", { name: "Usar OCR" })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByText("OCR no disponible")).toBeInTheDocument();
  });

  it("con el motor de OCR sin instalar sigue deshabilitado", () => {
    useCapabilities.setState({ caps: caps("ready", "missing") });
    render(<FromPdf />);
    expect(screen.getByRole("switch", { name: "Usar OCR" })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByText("OCR no disponible")).toBeInTheDocument();
  });

  describe("con OCR disponible", () => {
    beforeEach(() => {
      useCapabilities.setState({ caps: caps("ready", "ready") });
    });

    it("PDF con páginas sin texto: «Usar OCR» queda activado y lo explica", async () => {
      vi.mocked(textStatus).mockResolvedValue({ page_count: 2, pages_without_text: [0, 1], protected: false });
      render(<FromPdf />);
      expect(await screen.findByText("2 de 2 páginas no tienen texto.")).toBeInTheDocument();
      expect(screen.getByRole("switch", { name: "Usar OCR" })).toHaveAttribute("aria-checked", "true");
      expect(textStatus).toHaveBeenCalledWith(PDF, null);
    });

    it("PDF con texto: «Usar OCR» queda desactivado", async () => {
      render(<FromPdf />);
      await analysed();
      expect(screen.getByRole("switch", { name: "Usar OCR" })).toHaveAttribute("aria-checked", "false");
      expect(screen.queryByText(/no tienen texto/)).toBeNull();
    });

    it("la elección del usuario no se pisa cuando llega la respuesta", async () => {
      let done: (v: TextStatus) => void = () => undefined;
      vi.mocked(textStatus).mockReturnValue(new Promise((r) => (done = r)));
      render(<FromPdf />);
      fireEvent.click(screen.getByRole("switch", { name: "Usar OCR" }));
      expect(screen.getByRole("switch", { name: "Usar OCR" })).toHaveAttribute("aria-checked", "true");
      await act(async () => done({ page_count: 3, pages_without_text: [], protected: false }));
      expect(screen.getByRole("switch", { name: "Usar OCR" })).toHaveAttribute("aria-checked", "true");
    });

    it("el usuario puede desactivar lo que se activó solo", async () => {
      vi.mocked(textStatus).mockResolvedValue({ page_count: 2, pages_without_text: [0], protected: false });
      render(<FromPdf />);
      await screen.findByText("1 de 2 páginas no tiene texto.");
      fireEvent.click(screen.getByRole("switch", { name: "Usar OCR" }));
      expect(screen.getByRole("switch", { name: "Usar OCR" })).toHaveAttribute("aria-checked", "false");
      await convert();
      expect(vi.mocked(submitJob).mock.calls[0][0].options).not.toHaveProperty("ocr");
    });

    it("con OCR activo, el job lleva ocr, ocr_langs y el tiempo límite", async () => {
      vi.mocked(textStatus).mockResolvedValue({ page_count: 2, pages_without_text: [0, 1], protected: false });
      render(<FromPdf />);
      await screen.findByText("2 de 2 páginas no tienen texto.");
      await convert();
      expect(submitJob).toHaveBeenCalledWith({
        tool: "convert",
        inputs: [PDF],
        options: { to: "docx", engine_mode: "auto", ocr: true, ocr_langs: ["spa", "eng"], timeout_sec: 240 },
        output: "next_to_input",
      });
    });

    it("con OCR desactivado, el job no lleva ocr ni ocr_langs", async () => {
      render(<FromPdf />);
      await analysed();
      await convert();
      const options = vi.mocked(submitJob).mock.calls[0][0].options ?? {};
      expect(options).not.toHaveProperty("ocr");
      expect(options).not.toHaveProperty("ocr_langs");
    });

    it("con OCR activo se elige el idioma ahí mismo", async () => {
      render(<FromPdf />);
      await analysed();
      expect(screen.queryByRole("checkbox", { name: "Español" })).toBeNull();
      fireEvent.click(screen.getByRole("switch", { name: "Usar OCR" }));
      expect(await screen.findByRole("checkbox", { name: "Español" })).toBeChecked();
    });

    it("si el PDF pide contraseña al comprobar el texto, no se muestra ningún error", async () => {
      vi.mocked(textStatus).mockRejectedValue({ code: "password", message: "Protegido.", detail: null });
      render(<FromPdf />);
      await analysed();
      expect(screen.queryByRole("alert")).toBeNull();
      expect(screen.queryByLabelText("Introduce la contraseña")).toBeNull();
      expect(screen.getByRole("button", { name: "Convertir" })).toBeEnabled();
    });

    it("un PDF con contraseña de apertura deja el OCR apagado con su motivo", async () => {
      vi.mocked(textStatus).mockRejectedValue({ code: "password", message: "Protegido.", detail: null });
      render(<FromPdf />);
      expect(await screen.findByText(OCR_PROTECTED)).toBeInTheDocument();
      const sw = screen.getByRole("switch", { name: "Usar OCR" });
      expect(sw).toHaveAttribute("aria-disabled", "true");
      fireEvent.click(sw);
      expect(sw).toHaveAttribute("aria-checked", "false");
    });

    it("ignora la respuesta de un PDF que ya no es el elegido", async () => {
      let first: (v: TextStatus) => void = () => undefined;
      vi.mocked(textStatus)
        .mockReturnValueOnce(new Promise((r) => (first = r)))
        .mockResolvedValueOnce({ page_count: 1, pages_without_text: [], protected: false });
      render(<FromPdf />);
      await act(async () => useNav.setState({ pdfForOffice: String.raw`C:\docs\otro.pdf` }));
      await act(async () => first({ page_count: 9, pages_without_text: [0, 1, 2], protected: false }));
      expect(screen.queryByText(/no tienen texto/)).toBeNull();
      expect(screen.getByRole("switch", { name: "Usar OCR" })).toHaveAttribute("aria-checked", "false");
    });

    it("fallo no_text: ofrece «Reintentar con OCR» y reenvía con ocr y los idiomas", async () => {
      render(<FromPdf />);
      await analysed();
      await convert();
      act(() =>
        handler?.({ kind: "failed", id: "job-1", error: { code: "no_text", message: "Este PDF no tiene texto; prueba con OCR.", detail: null } }),
      );
      expect(screen.queryByRole("button", { name: "Reintentar con Word" })).toBeNull();
      await act(async () => {
        fireEvent.click(screen.getByRole("button", { name: "Reintentar con OCR" }));
      });
      expect(vi.mocked(submitJob).mock.calls[1][0].options).toMatchObject({
        to: "docx",
        engine_mode: "auto",
        ocr: true,
        ocr_langs: ["spa", "eng"],
      });
    });

    it("tras usar OCR, un fallo no_text_found no ofrece reintentos", async () => {
      vi.mocked(textStatus).mockResolvedValue({ page_count: 1, pages_without_text: [0], protected: false });
      render(<FromPdf />);
      await screen.findByText("La página no tiene texto.");
      await convert();
      act(() =>
        handler?.({ kind: "failed", id: "job-1", error: { code: "no_text_found", message: "El OCR no encontró texto legible en el documento.", detail: null } }),
      );
      expect(screen.queryByRole("button", { name: /Reintentar/ })).toBeNull();
    });

    it("con OCR usado, un aviso no ofrece «Reintentar con Word»", async () => {
      vi.mocked(textStatus).mockResolvedValue({ page_count: 1, pages_without_text: [0], protected: false });
      render(<FromPdf />);
      await screen.findByText("La página no tiene texto.");
      await convert();
      act(() =>
        handler?.({
          kind: "done",
          id: "job-1",
          outcome: { outputs: ["C:\\o.docx"], engine: "reflow", engines: ["reflow"], notices: ["El OCR leyó con poca seguridad; revisa el resultado."] },
        }),
      );
      expect(screen.getByText("El OCR leyó con poca seguridad; revisa el resultado.")).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Reintentar con Word" })).toBeNull();
    });

    it("un PDF protegido con OCR: muestra el rechazo, sin pedir contraseña", async () => {
      vi.mocked(textStatus).mockResolvedValue({ page_count: 1, pages_without_text: [0], protected: false });
      render(<FromPdf />);
      await screen.findByText("La página no tiene texto.");
      await convert();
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
    });

    it("PDF solo-propietario escaneado: el OCR no se activa solo y queda apagado con su motivo", async () => {
      vi.mocked(textStatus).mockResolvedValue({ page_count: 1, pages_without_text: [0], protected: true });
      render(<FromPdf />);
      expect(await screen.findByText(OCR_PROTECTED)).toBeInTheDocument();
      const sw = screen.getByRole("switch", { name: "Usar OCR" });
      expect(sw).toHaveAttribute("aria-checked", "false");
      expect(sw).toHaveAttribute("aria-disabled", "true");
      expect(sw).toHaveAccessibleDescription("Apagado: PDF protegido");
      fireEvent.click(sw);
      await convert();
      const options = vi.mocked(submitJob).mock.calls[0][0].options ?? {};
      expect(options).not.toHaveProperty("ocr");
      expect(options).not.toHaveProperty("ocr_langs");
    });

    it("PDF protegido: un fallo no_text no ofrece «Reintentar con OCR»", async () => {
      vi.mocked(textStatus).mockResolvedValue({ page_count: 1, pages_without_text: [0], protected: true });
      render(<FromPdf />);
      await screen.findByText(OCR_PROTECTED);
      await convert();
      act(() => handler?.({ kind: "failed", id: "job-1", error: { code: "no_text", message: "Sin texto.", detail: null } }));
      expect(screen.getByRole("alert")).toHaveTextContent("Sin texto.");
      expect(screen.queryByRole("button", { name: "Reintentar con OCR" })).toBeNull();
    });

    it("enviado con contraseña: un fallo no_text no ofrece «Reintentar con OCR»", async () => {
      vi.mocked(textStatus).mockRejectedValue({ code: "io", message: "No.", detail: null });
      render(<FromPdf />);
      await analysed();
      await convert();
      act(() => handler?.({ kind: "failed", id: "job-1", error: { code: "password", message: "Protegido.", detail: null } }));
      const input = screen.getByLabelText("Introduce la contraseña");
      fireEvent.change(input, { target: { value: "123" } });
      await act(async () => {
        fireEvent.submit(input.closest("form") as HTMLFormElement);
      });
      expect(vi.mocked(submitJob).mock.calls[1][0].options).toHaveProperty("password", "123");
      act(() => handler?.({ kind: "failed", id: "job-2", error: { code: "no_text", message: "Sin texto.", detail: null } }));
      expect(screen.getByRole("alert")).toHaveTextContent("Sin texto.");
      expect(screen.queryByRole("button", { name: "Reintentar con OCR" })).toBeNull();
    });

    it("mientras se analiza el PDF, el botón dice «Analizando…» y está deshabilitado", async () => {
      let done: (v: TextStatus) => void = () => undefined;
      vi.mocked(textStatus).mockReturnValue(new Promise((r) => (done = r)));
      render(<FromPdf />);
      expect(screen.getByRole("button", { name: "Analizando…" })).toBeDisabled();
      expect(screen.queryByRole("button", { name: "Convertir" })).toBeNull();
      await act(async () => done({ page_count: 1, pages_without_text: [0], protected: false }));
      expect(screen.getByRole("button", { name: "Convertir" })).toBeEnabled();
    });

    it("si el usuario ya eligió con el interruptor, no se espera al análisis", () => {
      vi.mocked(textStatus).mockReturnValue(new Promise(() => undefined));
      render(<FromPdf />);
      fireEvent.click(screen.getByRole("switch", { name: "Usar OCR" }));
      expect(screen.getByRole("button", { name: "Convertir" })).toBeEnabled();
    });

    it("un análisis cortado por otra petición se vuelve a pedir una vez", async () => {
      vi.mocked(textStatus)
        .mockRejectedValueOnce({ code: "cancelled", message: "Cancelado.", detail: null })
        .mockResolvedValueOnce({ page_count: 1, pages_without_text: [0], protected: false });
      render(<FromPdf />);
      expect(await screen.findByText("La página no tiene texto.")).toBeInTheDocument();
      expect(textStatus).toHaveBeenCalledTimes(2);
    });
  });

  it("sin OCR disponible no se espera al análisis", () => {
    vi.mocked(textStatus).mockReturnValue(new Promise(() => undefined));
    render(<FromPdf />);
    expect(screen.getByRole("button", { name: "Convertir" })).toBeEnabled();
  });

  it("envía tool convert, options.to, engine_mode auto y el timeout de Ajustes (nunca el motor global)", async () => {
    useNav.setState({ officeTarget: "pptx" });
    render(<FromPdf />);
    await convert();
    expect(submitJob).toHaveBeenCalledWith({
      tool: "convert",
      inputs: [PDF],
      options: { to: "pptx", engine_mode: "auto", timeout_sec: 240 },
      output: "next_to_input",
    });
    expect(useNav.getState().jobsOpen).toBe(true);
  });

  it("en curso: muestra carga", async () => {
    render(<FromPdf />);
    await convert();
    act(() => handler?.({ kind: "progress", id: "job-1", fraction: 0.3, stage: "página 2 de 5" }));
    expect(screen.getByRole("status")).toHaveTextContent(/Convirtiendo/);
  });

  it("éxito: muestra «Abrir» y abre el resultado", async () => {
    render(<FromPdf />);
    await convert();
    act(() =>
      handler?.({ kind: "done", id: "job-1", outcome: { outputs: [String.raw`C:\docs\informe.docx`], engine: "reflow", engines: ["reflow"] } }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Abrir" }));
    expect(openPath).toHaveBeenCalledWith(String.raw`C:\docs\informe.docx`);
  });

  it("Docx con aviso y Word listo: «Reintentar con Word» reenvía con ms_office", async () => {
    render(<FromPdf />);
    await convert();
    act(() =>
      handler?.({
        kind: "done",
        id: "job-1",
        outcome: { outputs: ["C:\\o.docx"], engine: "reflow", engines: ["reflow"], notices: ["Parte del texto no se pudo leer; prueba con OCR."] },
      }),
    );
    expect(screen.getByText("Parte del texto no se pudo leer; prueba con OCR.")).toBeInTheDocument();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Reintentar con Word" }));
    });
    expect(vi.mocked(submitJob).mock.calls[1][0].options).toMatchObject({ to: "docx", engine_mode: "ms_office" });
  });

  it("Docx fallido sin Word listo: solo «Reintentar»", async () => {
    useCapabilities.setState({ caps: caps("missing") });
    render(<FromPdf />);
    await convert();
    act(() => handler?.({ kind: "failed", id: "job-1", error: { code: "engine_failed", message: "Falló.", detail: null } }));
    expect(screen.getByRole("alert")).toHaveTextContent("Falló.");
    expect(screen.queryByRole("button", { name: "Reintentar con Word" })).toBeNull();
    expect(screen.getByRole("button", { name: "Reintentar" })).toBeInTheDocument();
  });

  it("Xlsx fallido: solo «Reintentar» genérico, aunque Word esté listo", async () => {
    useNav.setState({ officeTarget: "xlsx" });
    render(<FromPdf />);
    await convert();
    act(() => handler?.({ kind: "failed", id: "job-1", error: { code: "engine_failed", message: "Falló.", detail: null } }));
    expect(screen.queryByRole("button", { name: "Reintentar con Word" })).toBeNull();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Reintentar" }));
    });
    expect(vi.mocked(submitJob).mock.calls[1][0].options).toMatchObject({ to: "xlsx", engine_mode: "auto" });
  });

  it("no_text sin motor de OCR: sin ningún reintento", async () => {
    render(<FromPdf />);
    await convert();
    act(() =>
      handler?.({ kind: "failed", id: "job-1", error: { code: "no_text", message: "Este PDF no tiene texto; prueba con OCR.", detail: null } }),
    );
    expect(screen.getByRole("alert")).toHaveTextContent("prueba con OCR");
    expect(screen.queryByRole("button", { name: /Reintentar/ })).toBeNull();
  });

  it("no_text_found: el OCR no encontró nada, sin ningún reintento", async () => {
    render(<FromPdf />);
    await convert();
    act(() =>
      handler?.({ kind: "failed", id: "job-1", error: { code: "no_text_found", message: "El OCR no encontró texto legible en el documento.", detail: null } }),
    );
    expect(screen.getByRole("alert")).toHaveTextContent("no encontró texto legible");
    expect(screen.queryByRole("button", { name: /Reintentar/ })).toBeNull();
  });

  it("PDF protegido: pide la contraseña y reenvía con options.password", async () => {
    render(<FromPdf />);
    await convert();
    act(() => handler?.({ kind: "failed", id: "job-1", error: { code: "password", message: "Protegido.", detail: null } }));
    fireEvent.change(screen.getByLabelText("Introduce la contraseña"), { target: { value: "123" } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Abrir" }));
    });
    expect(vi.mocked(submitJob).mock.calls[1][0].options).toMatchObject({ to: "docx", password: "123", engine_mode: "auto" });
    expect(JSON.stringify(useJobs.getState().jobs)).not.toContain("123");
  });

  it("«Usar OCR» tiene etiqueta visible", () => {
    render(<FromPdf />);
    expect(screen.getByText("Usar OCR")).toBeInTheDocument();
  });

  it("tras fallar Word: ofrece «Reintentar con el motor de Seraphin» (auto) y oculta «Reintentar con Word»", async () => {
    render(<FromPdf />);
    await convert();
    act(() => handler?.({ kind: "done", id: "job-1", outcome: { outputs: ["C:\o.docx"], engine: "reflow", engines: ["reflow"], notices: ["Aviso."] } }));
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Reintentar con Word" }));
    });
    act(() => handler?.({ kind: "failed", id: "job-2", error: { code: "engine_failed", message: "Word falló.", detail: null, engine: "ms_office" } }));
    expect(screen.queryByRole("button", { name: "Reintentar con Word" })).toBeNull();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Reintentar con el motor de Seraphin" }));
    });
    expect(vi.mocked(submitJob).mock.calls[2][0].options).toMatchObject({ to: "docx", engine_mode: "auto" });
  });

  it("Docx correcto sin avisos: no hay botón de Word", async () => {
    render(<FromPdf />);
    await convert();
    act(() => handler?.({ kind: "done", id: "job-1", outcome: { outputs: ["C:\o.docx"], engine: "reflow", engines: ["reflow"] } }));
    expect(screen.getByRole("button", { name: "Abrir" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Reintentar/ })).toBeNull();
  });

  it("sin capacidades cargadas no se ofrece Word", async () => {
    useCapabilities.setState({ caps: null });
    render(<FromPdf />);
    await convert();
    act(() => handler?.({ kind: "done", id: "job-1", outcome: { outputs: ["C:\o.docx"], engine: "reflow", engines: ["reflow"], notices: ["Aviso."] } }));
    expect(screen.queryByRole("button", { name: "Reintentar con Word" })).toBeNull();
  });

  it("contraseña incorrecta: lo dice y vuelve a pedirla", async () => {
    render(<FromPdf />);
    await convert();
    const pwError = { code: "password", message: "Protegido.", detail: null };
    act(() => handler?.({ kind: "failed", id: "job-1", error: pwError }));
    fireEvent.change(screen.getByLabelText("Introduce la contraseña"), { target: { value: "mala" } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Abrir" }));
    });
    act(() => handler?.({ kind: "failed", id: "job-2", error: pwError }));
    expect(screen.getByText("La contraseña no es correcta.")).toBeInTheDocument();
  });

  const PASSWORD_ERROR = { code: "password", message: "El archivo está protegido con contraseña.", detail: null };

  async function enviarContrasena() {
    await convert();
    act(() => handler?.({ kind: "failed", id: "job-1", error: PASSWORD_ERROR }));
    fireEvent.change(screen.getByLabelText("Introduce la contraseña"), { target: { value: "123" } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Abrir" }));
    });
  }

  it("al enviar la contraseña se cierra el diálogo, y un fallo de otro tipo se ve", async () => {
    render(<FromPdf />);
    await enviarContrasena();
    expect(screen.queryByLabelText("Introduce la contraseña")).toBeNull();
    act(() => handler?.({ kind: "failed", id: "job-2", error: { code: "no_text", message: "Sin texto.", detail: null } }));
    expect(screen.queryByLabelText("Introduce la contraseña")).toBeNull();
    expect(screen.getByRole("alert")).toHaveTextContent("Sin texto.");
  });

  it("con contraseña no se ofrece «Reintentar con Word», ni con avisos ni al fallar", async () => {
    render(<FromPdf />);
    await enviarContrasena();
    act(() =>
      handler?.({ kind: "done", id: "job-2", outcome: { outputs: ["C:\o.docx"], engine: "reflow", engines: ["reflow"], notices: ["Aviso."] } }),
    );
    expect(screen.getByRole("button", { name: "Abrir" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Reintentar con Word" })).toBeNull();
    await convert();
    act(() => handler?.({ kind: "failed", id: "job-3", error: PASSWORD_ERROR }));
    fireEvent.change(screen.getByLabelText("Introduce la contraseña"), { target: { value: "123" } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Abrir" }));
    });
    act(() => handler?.({ kind: "failed", id: "job-4", error: { code: "engine_failed", message: "Falló.", detail: null } }));
    // Repetir sin la contraseña no sirve: para eso está «Convertir».
    expect(screen.queryByRole("button", { name: "Reintentar" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Reintentar con Word" })).toBeNull();
    expect(screen.getByRole("button", { name: "Convertir" })).toBeEnabled();
  });

  it("si se reintenta sin contraseña (desde Tareas), el diálogo no dice que era incorrecta", async () => {
    render(<FromPdf />);
    await enviarContrasena();
    act(() => handler?.({ kind: "failed", id: "job-2", error: { code: "engine_failed", message: "Falló.", detail: null } }));
    await act(async () => {
      await retry("job-2");
    });
    act(() => handler?.({ kind: "failed", id: "job-3", error: PASSWORD_ERROR }));
    expect(screen.getByLabelText("Introduce la contraseña")).toBeInTheDocument();
    expect(screen.queryByText("La contraseña no es correcta.")).toBeNull();
  });

  it("Word rechaza un PDF cifrado: no pide contraseña, lo dice y ofrece el motor de Seraphin", async () => {
    render(<FromPdf />);
    await convert();
    act(() => handler?.({ kind: "done", id: "job-1", outcome: { outputs: ["C:\o.docx"], engine: "reflow", engines: ["reflow"], notices: ["Aviso."] } }));
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Reintentar con Word" }));
    });
    act(() => handler?.({ kind: "failed", id: "job-2", error: { ...PASSWORD_ERROR, engine: "ms_office" } }));
    expect(screen.queryByLabelText("Introduce la contraseña")).toBeNull();
    expect(screen.getByRole("alert")).toHaveTextContent("protegido con contraseña");
    expect(screen.getByRole("button", { name: "Reintentar con el motor de Seraphin" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Reintentar" })).toBeNull();
  });

  it("la carpeta elegida se conserva al cambiar de PDF", async () => {
    vi.mocked(pickFolder).mockResolvedValueOnce("D:\\salida");
    render(<FromPdf />);
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Elegir carpeta…" }));
    });
    act(() => useNav.getState().setPdfForOffice(String.raw`C:\docs\otro.pdf`));
    expect(screen.getByText("Guardar en D:\\salida")).toBeInTheDocument();
  });

  it("soltar otro PDF reinicia el resultado", async () => {
    render(<FromPdf />);
    await convert();
    act(() => handler?.({ kind: "failed", id: "job-1", error: { code: "engine_failed", message: "Falló.", detail: null } }));
    expect(screen.getByRole("alert")).toBeInTheDocument();
    act(() => useNav.getState().setPdfForOffice(String.raw`C:\docs\otro.pdf`));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByText("otro.pdf")).toBeInTheDocument();
  });

  it("sigue la cadena de reintentos hecha desde el panel de Tareas (sin fallo obsoleto)", async () => {
    render(<FromPdf />);
    await convert();
    act(() => handler?.({ kind: "failed", id: "job-1", error: { code: "engine_failed", message: "Falló.", detail: null } }));
    expect(screen.getByRole("alert")).toHaveTextContent("Falló.");
    await act(async () => {
      await retry("job-1");
    });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByRole("status")).toHaveTextContent(/Convirtiendo/);
    act(() => handler?.({ kind: "done", id: "job-2", outcome: { outputs: ["C:\o.docx"], engine: "reflow", engines: ["reflow"] } }));
    expect(screen.getByRole("button", { name: "Abrir" })).toBeInTheDocument();
  });
});
