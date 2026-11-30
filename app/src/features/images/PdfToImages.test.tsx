import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";

let handler: ((e: unknown) => void) | undefined;
let nextId = 0;
vi.mock("../../ipc/native", () => ({
  pickPdfs: vi.fn(async () => []),
  pickFolder: vi.fn(async () => null),
}));
vi.mock("../../ipc/client", () => ({
  onJobEvent: vi.fn(async (h: (e: unknown) => void) => {
    handler = h;
    return () => {};
  }),
  submitJob: vi.fn(async () => `job-${++nextId}`),
}));

import { submitJob } from "../../ipc/client";
import { useNav } from "../home/nav";
import { useJobs } from "../jobs/store";
import { PdfToImages } from "./PdfToImages";

const PDF = String.raw`C:\docs\protegido.pdf`;
const passwordError = { code: "password", message: "Este PDF está protegido con contraseña.", detail: null };

beforeEach(() => {
  nextId = 0;
  vi.mocked(submitJob).mockClear();
  useJobs.getState().reset();
  useNav.setState({ screen: "pdf-to-images", pdfForImages: PDF, imageFormat: "png", notice: null });
});
afterEach(cleanup);

/** Pulsa «Convertir» y deja que se envíe la tarea. */
async function convert() {
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Convertir" }));
  });
}

describe("PdfToImages con PDF protegido", () => {
  it("al fallar con «password» pide la contraseña y reenvía con options.password", async () => {
    render(<PdfToImages />);
    await convert();
    expect(vi.mocked(submitJob).mock.calls[0][0].options).not.toHaveProperty("password");

    act(() => handler?.({ kind: "failed", id: "job-1", error: passwordError }));
    expect(screen.getByLabelText("Introduce la contraseña")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Introduce la contraseña"), { target: { value: "123" } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Abrir" }));
    });
    expect(vi.mocked(submitJob).mock.calls[1][0].options).toMatchObject({ to: "png", password: "123" });
    // La contraseña no se conserva en el estado de tareas.
    expect(JSON.stringify(useJobs.getState().jobs)).not.toContain("123");
  });

  it("si la contraseña es incorrecta lo dice y vuelve a pedirla", async () => {
    render(<PdfToImages />);
    await convert();
    act(() => handler?.({ kind: "failed", id: "job-1", error: passwordError }));
    fireEvent.change(screen.getByLabelText("Introduce la contraseña"), { target: { value: "mala" } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Abrir" }));
    });
    act(() => handler?.({ kind: "failed", id: "job-2", error: passwordError }));
    expect(screen.getByText("La contraseña no es correcta.")).toBeInTheDocument();
  });

  it("Cancelar vuelve al formulario sin enviar nada", async () => {
    render(<PdfToImages />);
    await convert();
    act(() => handler?.({ kind: "failed", id: "job-1", error: passwordError }));
    fireEvent.click(screen.getByRole("button", { name: "Cancelar" }));
    expect(screen.getByRole("button", { name: "Convertir" })).toBeInTheDocument();
    expect(submitJob).toHaveBeenCalledTimes(1);
  });

  it("otros errores no piden contraseña", async () => {
    render(<PdfToImages />);
    await convert();
    act(() =>
      handler?.({ kind: "failed", id: "job-1", error: { code: "io", message: "No se pudo.", detail: null } }),
    );
    expect(screen.queryByLabelText("Introduce la contraseña")).toBeNull();
  });
});
