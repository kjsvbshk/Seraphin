import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";

let nextJob = 0;
vi.mock("../../ipc/native", () => ({
  pickPdfs: vi.fn(async () => []),
  pickFiles: vi.fn(async () => []),
  pickFolder: vi.fn(async () => null),
}));
vi.mock("../../ipc/client", async (original) => ({
  ...(await original<typeof import("../../ipc/client")>()),
  onJobEvent: vi.fn(async () => () => {}),
  submitJob: vi.fn(async () => `job-${++nextJob}`),
  openPath: vi.fn(async () => undefined),
  revealInFolder: vi.fn(async () => undefined),
  openDocument: vi.fn(),
  closeDocument: vi.fn(async () => undefined),
}));

import { openDocument, submitJob } from "../../ipc/client";
import type { DocInfo } from "../../ipc/types";
import { useCapabilities } from "../capabilities/store";
import { handleDrop } from "../home/drop";
import { useNav } from "../home/nav";
import { useJobs } from "../jobs/store";
import { useOrganize } from "../organize/store";
import { useViewer } from "../viewer/store";
import { CropScreen } from "./CropScreen";
import { useEditor } from "./store";

const doc = (path: string): DocInfo => ({
  doc_id: `doc-${path}`,
  name: path.split("/").pop() ?? path,
  page_count: 3,
  pages: Array.from({ length: 3 }, () => [600, 800]),
});

beforeEach(() => {
  nextJob = 0;
  vi.mocked(submitJob).mockClear();
  vi.mocked(openDocument).mockReset().mockImplementation(async (p) => doc(p));
  useOrganize.getState().reset();
  useEditor.getState().reset();
  useViewer.getState().reset();
  useJobs.getState().reset();
  useCapabilities.setState({ caps: { sources: [], targets: [], pairs: [], engines: [{ id: "qpdf", availability: "ready", detail: null }] } });
  useNav.setState({ screen: "crop", notice: null, jobsOpen: false, leaveGuard: null });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const flush = () => act(() => new Promise<void>((r) => setTimeout(r, 0)));
const button = (name: string | RegExp) => screen.getByRole("button", { name });
async function click(name: string | RegExp) {
  await act(async () => {
    fireEvent.click(button(name));
  });
  await flush();
}
const lastSpec = () => vi.mocked(submitJob).mock.calls[vi.mocked(submitJob).mock.calls.length - 1][0];

/** La superficie de la página, de 300 × 400 px en (10, 20): medio píxel por punto. */
function surface(): HTMLElement {
  const el = screen.getByRole("group", { name: /^Página \d+ de/ });
  el.getBoundingClientRect = () => ({ left: 10, top: 20, width: 300, height: 400 }) as DOMRect;
  return el;
}
const at = (x: number, y: number) => ({ clientX: 10 + x / 2, clientY: 20 + y / 2, button: 0, pointerId: 1 });
function dragOnPage(from: [number, number], to: [number, number]) {
  const el = surface();
  fireEvent.pointerDown(el, at(...from));
  fireEvent.pointerMove(el, at(...to));
  fireEvent.pointerUp(el, at(...to));
}
const zone = () => screen.queryByRole("button", { name: /^Zona que se queda, en x / });
const key = (el: Element, k: string, mods: { ctrlKey?: boolean; shiftKey?: boolean } = {}) => fireEvent.keyDown(el, { key: k, ...mods });

async function openCrop(path = "C:/a.pdf") {
  render(<CropScreen />);
  act(() => handleDrop([path]));
  await flush();
}

describe("Recortar", () => {
  it("estados: sin PDF lo pide; avisa de que oculta pero no borra", () => {
    render(<CropScreen />);
    expect(button("Recortar PDF")).toBeDisabled();
    expect(screen.getByText("Añade un PDF.")).toBeInTheDocument();
    expect(screen.getByText(/oculta lo que queda fuera de la zona, pero no lo borra/)).toBeInTheDocument();
  });

  it("con PDF pide dibujar la zona; payload exacto de la zona arrastrada", async () => {
    await openCrop();
    expect(button("Recortar PDF")).toBeDisabled();
    dragOnPage([100, 120], [300, 420]);
    expect(zone()).toHaveAccessibleName("Zona que se queda, en x 100, y 120, 200 por 300 puntos");
    await click("Recortar PDF");
    expect(lastSpec()).toEqual({
      tool: "docops",
      inputs: ["C:/a.pdf"],
      options: { op: "crop", area: { x: 100, y: 120, w: 200, h: 300 }, reference: 1 },
      output: "next_to_input",
    });
  });

  it("lleva los rangos y la página donde se dibujó", async () => {
    await openCrop();
    await click("Página siguiente");
    dragOnPage([60, 80], [260, 380]);
    fireEvent.change(screen.getByLabelText(/Páginas \(vacío = todas\)/), { target: { value: "2-3" } });
    await click("Recortar PDF");
    expect(lastSpec().options).toEqual({ op: "crop", area: { x: 60, y: 80, w: 200, h: 300 }, reference: 2, pages: "2-3" });
  });

  it("un rango que no vale desactiva el botón", async () => {
    await openCrop();
    dragOnPage([100, 100], [300, 300]);
    fireEvent.change(screen.getByLabelText(/Páginas \(vacío = todas\)/), { target: { value: "9" } });
    expect(button("Recortar PDF")).toBeDisabled();
  });

  it("solo con el teclado: Intro crea la zona, flechas la mueven y cambian el tamaño, Supr la quita", async () => {
    await openCrop();
    key(surface(), "Enter");
    const box = zone()!;
    expect(box).toHaveFocus();
    expect(box).toHaveAccessibleName("Zona que se queda, en x 120, y 160, 360 por 480 puntos");
    key(box, "ArrowRight");
    key(box, "ArrowDown", { shiftKey: true });
    key(box, "ArrowLeft", { ctrlKey: true, shiftKey: true });
    key(box, "ArrowUp", { ctrlKey: true });
    expect(box).toHaveAccessibleName("Zona que se queda, en x 121, y 170, 350 por 479 puntos");
    await click("Recortar PDF");
    expect(lastSpec().options).toEqual({ op: "crop", area: { x: 121, y: 170, w: 350, h: 479 }, reference: 1 });
    key(box, "Delete");
    expect(zone()).toBeNull();
    expect(surface()).toHaveFocus();
    expect(button("Recortar PDF")).toBeDisabled();
  });

  it("las medidas se escriben con números y «Elegir otra zona» la quita", async () => {
    await openCrop();
    dragOnPage([100, 100], [300, 300]);
    fireEvent.change(screen.getByLabelText("Ancho"), { target: { value: "50" } });
    fireEvent.change(screen.getByLabelText("Posición X"), { target: { value: "20" } });
    expect(zone()).toHaveAccessibleName("Zona que se queda, en x 20, y 100, 50 por 200 puntos");
    await click("Elegir otra zona");
    expect(zone()).toBeNull();
    expect(button("Recortar PDF")).toBeDisabled();
  });

  it("una zona menor de 10 × 10 no se envía y lo dice", async () => {
    await openCrop();
    dragOnPage([100, 100], [300, 300]);
    fireEvent.change(screen.getByLabelText("Ancho"), { target: { value: "9" } });
    expect(button("Recortar PDF")).toBeDisabled();
    expect(screen.getByText(/al menos 10 × 10/)).toBeInTheDocument();
  });
});
