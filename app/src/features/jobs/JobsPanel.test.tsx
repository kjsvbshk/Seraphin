import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

vi.mock("../../ipc/client", () => ({
  onJobEvent: vi.fn(async () => () => {}),
  submitJob: vi.fn(async () => "job-new"),
  cancelJob: vi.fn(async () => undefined),
  openPath: vi.fn(async () => undefined),
  revealInFolder: vi.fn(async () => undefined),
}));

import { submitJob } from "../../ipc/client";
import { JobsPanel } from "./JobsPanel";
import { useJobs } from "./store";

beforeEach(() => {
  vi.mocked(submitJob).mockClear();
  useJobs.getState().reset();
});
afterEach(cleanup);

const specTo = (to: string, engine_mode = "ms_office") => ({
  tool: "convert",
  inputs: ["C:\\a.pdf"],
  options: { to, engine_mode },
  output: "next_to_input" as const,
});

describe("JobsPanel y destinos que no son PDF", () => {
  it("Word falló en PDF→Docx: ofrece el motor de Seraphin (auto) y no LibreOffice", async () => {
    const spec = specTo("docx");
    useJobs.getState().register("w", "a.pdf", undefined, { spec });
    useJobs.getState().apply({ kind: "failed", id: "w", error: { code: "engine_failed", message: "Word falló.", detail: null, engine: "ms_office" } });
    render(<JobsPanel />);
    expect(screen.queryByRole("button", { name: "Reintentar con LibreOffice" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Reintentar con el motor de Seraphin" }));
    await waitFor(() => expect(submitJob).toHaveBeenCalled());
    expect(submitJob).toHaveBeenCalledWith({ ...spec, options: { to: "docx", engine_mode: "auto" } });
  });

  it("Word rechazó un PDF cifrado (PDF→Docx): ofrece el motor de Seraphin", async () => {
    const spec = specTo("docx");
    useJobs.getState().register("c", "a.pdf", undefined, { spec });
    useJobs.getState().apply({ kind: "failed", id: "c", error: { code: "password", message: "Protegido.", detail: null, engine: "ms_office" } });
    render(<JobsPanel />);
    expect(screen.queryByRole("button", { name: "Reintentar" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Reintentar con el motor de Seraphin" }));
    await waitFor(() => expect(submitJob).toHaveBeenCalled());
    expect(submitJob).toHaveBeenCalledWith({ ...spec, options: { to: "docx", engine_mode: "auto" } });
  });

  it("fallo de Office en un destino xlsx: ni LibreOffice ni motor de Seraphin", () => {
    useJobs.getState().register("x", "a.pdf", undefined, { spec: specTo("xlsx") });
    useJobs.getState().apply({ kind: "failed", id: "x", error: { code: "engine_failed", message: "Falló.", detail: null, engine: "ms_office" } });
    render(<JobsPanel />);
    expect(screen.queryByRole("button", { name: "Reintentar con LibreOffice" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Reintentar con el motor de Seraphin" })).toBeNull();
  });

  it("EngineUnavailable con ms_office pedido y destino no PDF: sin el texto de LibreOffice", () => {
    useJobs.getState().register("u", "a.pdf", undefined, { spec: specTo("pptx") });
    useJobs.getState().apply({ kind: "failed", id: "u", error: { code: "engine_unavailable", message: "No disponible.", detail: null } });
    render(<JobsPanel />);
    expect(screen.queryByText(/Puedes convertir con LibreOffice/)).toBeNull();
    expect(screen.queryByRole("button", { name: "Reintentar con LibreOffice" })).toBeNull();
  });

  it("destino PDF: sigue ofreciendo LibreOffice", () => {
    useJobs.getState().register("p", "a.docx", undefined, { spec: { ...specTo("pdf"), inputs: ["C:\\a.docx"] } });
    useJobs.getState().apply({ kind: "failed", id: "p", error: { code: "engine_failed", message: "Falló.", detail: null, engine: "ms_office" } });
    render(<JobsPanel />);
    expect(screen.getByRole("button", { name: "Reintentar con LibreOffice" })).toBeInTheDocument();
  });
});

describe("JobsPanel y rechazos con motivo para el usuario", () => {
  const fail = (code: "unsupported" | "engine_failed") => {
    useJobs.getState().register("r", "a.pdf", undefined, { spec: specTo("pdf", "auto") });
    useJobs.getState().apply({
      kind: "failed",
      id: "r",
      error: { code, message: "Mensaje general.", detail: "El PDF está firmado.", user_detail: true },
    });
    render(<JobsPanel />);
  };

  it("unsupported con motivo: solo el motivo, sin el mensaje general", () => {
    fail("unsupported");
    expect(screen.getByRole("alert")).toHaveTextContent("El PDF está firmado.");
    expect(screen.queryByText("Mensaje general.")).toBeNull();
    expect(screen.getAllByText("El PDF está firmado.")).toHaveLength(1);
  });

  it("otros códigos: mensaje y motivo", () => {
    fail("engine_failed");
    expect(screen.getByRole("alert")).toHaveTextContent("Mensaje general.");
    expect(screen.getByText("El PDF está firmado.")).toBeInTheDocument();
  });
});

describe("JobsPanel y Organizar", () => {
  it("dice con qué se hizo y deja leer enteros los avisos largos", () => {
    const aviso = "Al combinar documentos se pierden los marcadores, los archivos adjuntos y la protección de los originales.";
    const spec = { tool: "organize", inputs: ["C:/a.pdf"], options: { op: "merge" }, output: "next_to_input" as const };
    useJobs.getState().register("o", "Unir 2 PDF", undefined, { spec });
    useJobs.getState().apply({ kind: "done", id: "o", outcome: { outputs: ["C:/a-unido.pdf"], engine: "qpdf", engines: ["qpdf"], notices: [aviso] } });
    render(<JobsPanel />);
    expect(screen.getByText("Hecho con qpdf")).toBeInTheDocument();
    expect(screen.getByText(aviso)).toHaveClass("break-words");
    expect(screen.getByText(aviso)).not.toHaveClass("truncate");
  });
});

describe("JobsPanel y el reintento genérico", () => {
  const failed = { code: "engine_failed" as const, message: "Falló.", detail: null };

  it("no ofrece Reintentar si la tarea usó contraseña (se borró del spec)", () => {
    const spec = {
      tool: "organize",
      inputs: ["C:\\a.pdf"],
      options: { op: "merge", passwords: ["secreta"] },
      output: "next_to_input" as const,
    };
    useJobs.getState().register("p", "Unir", undefined, { spec });
    useJobs.getState().apply({ kind: "failed", id: "p", error: failed });
    render(<JobsPanel />);
    expect(screen.queryByRole("button", { name: "Reintentar" })).toBeNull();
  });

  it("sin contraseña sigue ofreciendo Reintentar", () => {
    const spec = { tool: "organize", inputs: ["C:\\a.pdf"], options: { op: "merge" }, output: "next_to_input" as const };
    useJobs.getState().register("q", "Unir", undefined, { spec });
    useJobs.getState().apply({ kind: "failed", id: "q", error: failed });
    render(<JobsPanel />);
    expect(screen.getByRole("button", { name: "Reintentar" })).toBeTruthy();
  });
});
