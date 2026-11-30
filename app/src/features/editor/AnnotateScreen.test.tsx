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
  openDocument: vi.fn(),
  closeDocument: vi.fn(async () => undefined),
  listAnnotations: vi.fn(),
  pageTextRects: vi.fn(),
}));

import { SpError, listAnnotations, openDocument, pageTextRects, submitJob } from "../../ipc/client";
import type { DocInfo, ExistingAnnotation, TextLines } from "../../ipc/types";
import { useCapabilities } from "../capabilities/store";
import { handleDrop } from "../home/drop";
import { useNav } from "../home/nav";
import { useJobs } from "../jobs/store";
import { useOrganize } from "../organize/store";
import { useViewer } from "../viewer/store";
import { AnnotateScreen } from "./AnnotateScreen";
import { useEditor } from "./store";

const box = (x: number, y: number, w: number, h: number) => ({ x, y, w, h });

const doc = (path: string): DocInfo => ({
  doc_id: `doc-${path}`,
  name: path.split("/").pop() ?? path,
  page_count: 3,
  pages: Array.from({ length: 3 }, () => [600, 800]),
});

/** Una línea a media página con tres palabras; la última, lejos. */
const LINES: TextLines = [[box(210, 392, 40, 16), box(260, 392, 60, 16), box(500, 392, 30, 16)]];

const EXISTING: ExistingAnnotation[] = [
  { page: 1, index: 0, key: "k0", kind: "highlight", at: box(10, 10, 100, 20), text: "Revisar esta cifra", reply: false, pages: [1] },
  { page: 2, index: 4, key: "k4", kind: "note", at: box(30, 40, 20, 20), text: "De acuerdo", reply: true, pages: [2] },
  { page: 1, index: 2, key: "k2", kind: "square", at: box(30, 40, 20, 20), text: "", reply: false, pages: [1, 3] },
];

beforeEach(() => {
  nextJob = 0;
  vi.mocked(submitJob).mockClear();
  vi.mocked(openDocument).mockReset().mockImplementation(async (p) => doc(p));
  vi.mocked(listAnnotations).mockReset().mockResolvedValue(EXISTING);
  vi.mocked(pageTextRects).mockReset().mockResolvedValue(LINES);
  useOrganize.getState().reset();
  useEditor.getState().reset();
  useViewer.getState().reset();
  useJobs.getState().reset();
  useCapabilities.setState({ caps: { sources: [], targets: [], pairs: [], engines: [{ id: "qpdf", availability: "ready", detail: null }] } });
  useNav.setState({ screen: "annotate", notice: null, jobsOpen: false, leaveGuard: null });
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
const key = (el: Element, k: string, mods: { ctrlKey?: boolean; shiftKey?: boolean } = {}) => fireEvent.keyDown(el, { key: k, ...mods });

async function openAnnotate(path = "C:/a.pdf") {
  render(<AnnotateScreen />);
  act(() => handleDrop([path]));
  await flush();
  await flush();
}

describe("Anotar", () => {
  it("estados: sin PDF lo pide; con PDF lista lo que se puede quitar, o dice que no hay, o el error", async () => {
    render(<AnnotateScreen />);
    expect(button("Anotar PDF")).toBeDisabled();
    expect(screen.getByText("Añade un PDF.")).toBeInTheDocument();
    cleanup();

    vi.mocked(listAnnotations).mockResolvedValue([]);
    await openAnnotate();
    expect(screen.getByText("Este PDF no tiene anotaciones que se puedan quitar.")).toBeInTheDocument();
    expect(button("Anotar PDF")).toBeDisabled();
    cleanup();

    vi.mocked(listAnnotations).mockRejectedValue(new SpError({ code: "corrupt_pdf", message: "El PDF está dañado.", detail: null }));
    await openAnnotate("C:/b.pdf");
    expect(screen.getByRole("alert")).toHaveTextContent("El PDF está dañado.");
  });

  it("resaltar con el teclado: Intro marca una zona que se ajusta a las palabras", async () => {
    await openAnnotate();
    await click("Resaltar");
    key(surface(), "Enter");
    await flush();
    expect(pageTextRects).toHaveBeenCalledWith("C:/a.pdf", 1, null);
    const zone = screen.getByRole("button", { name: /^Resaltado, en x / });
    expect(zone).toHaveFocus();
    expect(zone).toHaveAccessibleName("Resaltado, en x 200, y 390, 200 por 20 puntos");
    // Ampliada con Ctrl y las flechas, alcanza la tercera palabra (las de fuera no cuentan).
    for (let i = 0; i < 13; i++) key(zone, "ArrowRight", { ctrlKey: true, shiftKey: true });
    await click("Anotar PDF");
    expect(lastSpec()).toEqual({
      tool: "docops",
      inputs: ["C:/a.pdf"],
      options: { op: "annotate", add: [{ page: 1, mark: { type: "highlight", rects: [box(210, 392, 320, 16)], color: "#ffd400" } }], remove: [] },
      output: "next_to_input",
    });
  });

  it("formas, flecha y nota: payload exacto", async () => {
    await openAnnotate();
    await click("Rectángulo");
    dragOnPage([100, 100], [300, 200]);
    await click("Flecha");
    dragOnPage([50, 500], [250, 600]);
    await click("Nota");
    dragOnPage([400, 100], [400, 100]);
    fireEvent.change(screen.getByLabelText("Texto de la nota"), { target: { value: "Revisar\nla cifra" } });
    await click("Anotar PDF");
    expect(lastSpec().options).toEqual({
      op: "annotate",
      add: [
        { page: 1, mark: { type: "square", at: box(100, 100, 200, 100), color: "#d11a2a", width: 2 } },
        { page: 1, mark: { type: "arrow", from: [50, 500], to: [250, 600], color: "#d11a2a", width: 2 } },
        { page: 1, mark: { type: "note", at: [400, 100], text: "Revisar\nla cifra", color: "#ffd400" } },
      ],
      remove: [],
    });
  });

  it("una nota sin texto no se puede aplicar; Supr la quita", async () => {
    await openAnnotate();
    await click("Nota");
    key(surface(), "Enter");
    expect(button("Anotar PDF")).toBeDisabled();
    expect(screen.getByText("Escribe el texto de cada nota.")).toBeInTheDocument();
    key(screen.getByRole("button", { name: /^Nota, en x / }), "Delete");
    expect(screen.queryByRole("button", { name: /^Nota, en x / })).toBeNull();
  });

  it("quitar: se eligen de la lista y solo viaja cómo encontrarlas", async () => {
    await openAnnotate();
    expect(screen.getByText("Revisar esta cifra")).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "Quitar el resaltado de la página 1" })).not.toBeChecked();
    fireEvent.click(screen.getByRole("checkbox", { name: "Quitar la nota (respuesta) de la página 2" }));
    expect(screen.getByText(/las respuestas de otros se conservan/)).toBeInTheDocument();
    await click("Anotar PDF");
    expect(lastSpec().options).toEqual({ op: "annotate", add: [], remove: [{ page: 2, index: 4, key: "k4" }] });
  });

  it("una anotación que comparten varias páginas lo dice", async () => {
    await openAnnotate();
    expect(screen.getByRole("checkbox", { name: "Quitar el rectángulo de las páginas 1 y 3" })).toBeInTheDocument();
  });

  it("si no se pudo leer el texto, se puede volver a intentar", async () => {
    vi.mocked(pageTextRects).mockRejectedValueOnce(new SpError({ code: "engine_failed", message: "Falló.", detail: null }));
    await openAnnotate();
    await click("Resaltar");
    key(surface(), "Enter");
    await flush();
    expect(screen.getByText(/No se pudo leer el texto de la página 1/)).toBeInTheDocument();
    await click("Volver a leer el texto");
    await flush();
    expect(screen.queryByText(/No se pudo leer el texto/)).toBeNull();
    expect(pageTextRects).toHaveBeenCalledTimes(2);
    await click("Anotar PDF");
    const added = (lastSpec().options as { add: { mark: { rects: unknown } }[] }).add;
    expect(added[0].mark.rects).toEqual([box(210, 392, 110, 16)]);
  });

  it("subrayar y tachar avisan de que siguen el texto horizontal", async () => {
    await openAnnotate();
    expect(screen.queryByText(/se ve en vertical/)).toBeNull();
    await click("Subrayar");
    expect(screen.getByText(/se ve en vertical/)).toBeInTheDocument();
  });

  it("salir o cambiar de PDF con cambios sin aplicar pide confirmación; otro PDF no los hereda", async () => {
    await openAnnotate();
    await click("Rectángulo");
    dragOnPage([100, 100], [300, 200]);
    act(() => useNav.getState().go("home"));
    expect(useNav.getState().screen).toBe("annotate");
    expect(screen.getByRole("alertdialog")).toHaveTextContent("anotado");
    await click("Seguir editando");
    act(() => handleDrop(["C:/b.pdf"]));
    await flush();
    expect(screen.getByRole("alertdialog")).toBeInTheDocument();
    await click("Descartar cambios");
    await flush();
    expect(screen.queryAllByRole("button", { name: /^Rectángulo, en x / })).toHaveLength(0);
    expect(useOrganize.getState().lists.annotate[0].path).toBe("C:/b.pdf");
    expect(button("Anotar PDF")).toBeDisabled();
  });
});
