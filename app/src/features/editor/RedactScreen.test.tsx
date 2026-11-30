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
import { RedactScreen } from "./RedactScreen";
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
  useNav.setState({ screen: "redact", notice: null, jobsOpen: false, leaveGuard: null });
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
const zones = () => screen.queryAllByRole("button", { name: /^Zona para tachar, en x / });
const key = (el: Element, k: string, mods: { ctrlKey?: boolean; shiftKey?: boolean } = {}) => fireEvent.keyDown(el, { key: k, ...mods });

async function openRedact(path = "C:/a.pdf") {
  render(<RedactScreen />);
  act(() => handleDrop([path]));
  await flush();
}

describe("Redactar", () => {
  it("estados: sin PDF lo pide; por defecto la copia segura y dice lo que se pierde", () => {
    render(<RedactScreen />);
    expect(button("Redactar PDF")).toBeDisabled();
    expect(screen.getByText("Añade un PDF.")).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "Copia segura" })).toBeChecked();
    const facts = screen.getByRole("list", { name: "Qué hace este modo" });
    for (const text of [/Cada página de la copia es una imagen/, /no se quita si no lo marcas/, /texto seleccionable en todo el documento/, /«PDF con OCR»/, /enlaces, marcadores, metadatos, adjuntos/, /firma digital/, /200 ppp/, /JPEG/, /menos de 4 letras no se buscan sueltas/]) {
      expect(facts).toHaveTextContent(text);
    }
  });

  it("conservar el texto se elige aparte, sin promesas absolutas, y viaja en la petición", async () => {
    await openRedact();
    dragOnPage([100, 120], [300, 160]);
    fireEvent.click(screen.getByRole("radio", { name: "Conservar el texto" }));
    const facts = screen.getByRole("list", { name: "Qué hace este modo" });
    for (const text of [/intenta conservar el texto/, /No es tan seguro como la copia segura/, /puede quedar algo de lo tachado/, /no se quita si no lo marcas/, /200 ppp/, /JPEG/, /menos de 4 letras no se buscan sueltas/]) {
      expect(facts).toHaveTextContent(text);
    }
    expect(facts).not.toHaveTextContent(/Cada página de la copia es una imagen/);
    await click("Redactar PDF");
    expect(lastSpec().options).toEqual({ op: "redact", areas: [{ page: 1, at: { x: 100, y: 120, w: 200, h: 40 } }], keep_text: true });
  });

  it("varias zonas en varias páginas: payload exacto", async () => {
    await openRedact();
    expect(button("Redactar PDF")).toBeDisabled();
    dragOnPage([100, 120], [300, 160]);
    dragOnPage([100, 200], [200, 240]);
    await click("Página siguiente");
    dragOnPage([60, 80], [260, 380]);
    expect(screen.getByText("3 zonas en las páginas 1 y 2.")).toBeInTheDocument();
    await click("Redactar PDF");
    expect(lastSpec()).toEqual({
      tool: "docops",
      inputs: ["C:/a.pdf"],
      options: {
        op: "redact",
        areas: [
          { page: 1, at: { x: 100, y: 120, w: 200, h: 40 } },
          { page: 1, at: { x: 100, y: 200, w: 100, h: 40 } },
          { page: 2, at: { x: 60, y: 80, w: 200, h: 300 } },
        ],
        keep_text: false,
      },
      output: "next_to_input",
    });
  });

  it("solo con el teclado: Intro añade, las flechas mueven y cambian el tamaño, Supr quita", async () => {
    await openRedact();
    key(surface(), "Enter");
    const zone = zones()[0];
    expect(zone).toHaveFocus();
    expect(zone).toHaveAccessibleName("Zona para tachar, en x 200, y 385, 200 por 30 puntos");
    key(zone, "ArrowRight", { shiftKey: true });
    key(zone, "ArrowDown", { ctrlKey: true, shiftKey: true });
    await click("Redactar PDF");
    expect(lastSpec().options).toEqual({ op: "redact", areas: [{ page: 1, at: { x: 210, y: 385, w: 200, h: 40 } }], keep_text: false });
    key(zone, "Delete");
    expect(zones()).toHaveLength(0);
    expect(button("Redactar PDF")).toBeDisabled();
  });

  it("la lista de zonas lleva a su página y las quita", async () => {
    await openRedact();
    dragOnPage([100, 100], [300, 200]);
    await click("Página siguiente");
    dragOnPage([100, 100], [300, 200]);
    await click("Ir a la zona 1 (página 1)");
    expect(surface()).toHaveAccessibleName("Página 1 de 3");
    await click("Quitar la zona 1 (página 1)");
    expect(screen.getByText("1 zona en la página 2.")).toBeInTheDocument();
  });

  it("en «Mover zonas» arrastrar sobre la página no crea otra", async () => {
    await openRedact();
    dragOnPage([100, 100], [300, 200]);
    await click("Mover zonas");
    dragOnPage([300, 300], [400, 400]);
    expect(zones()).toHaveLength(1);
  });

  it("salir o cambiar de PDF con zonas sin aplicar pide confirmación; otro PDF no las hereda", async () => {
    await openRedact();
    dragOnPage([100, 100], [300, 200]);
    act(() => useNav.getState().go("home"));
    expect(useNav.getState().screen).toBe("redact");
    await click("Seguir editando");
    act(() => handleDrop(["C:/b.pdf"]));
    await flush();
    expect(screen.getByRole("alertdialog")).toBeInTheDocument();
    expect(zones()).toHaveLength(1);
    await click("Descartar cambios");
    expect(zones()).toHaveLength(0);
    expect(useOrganize.getState().lists.redact[0].path).toBe("C:/b.pdf");
  });

  it("una imagen soltada no es un sello aquí", async () => {
    await openRedact();
    act(() => handleDrop(["C:/foto.png"]));
    await flush();
    expect(useEditor.getState().stamp).toBeNull();
  });
});
