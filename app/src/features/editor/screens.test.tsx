import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";

let handler: ((e: unknown) => void) | undefined;
let nextJob = 0;
let nextSig = 0;
let closeHandler: (() => void) | undefined;
vi.mock("../../ipc/native", () => ({
  pickPdfs: vi.fn(async () => []),
  pickFiles: vi.fn(async () => []),
  pickFolder: vi.fn(async () => null),
}));
vi.mock("../../ipc/client", async (original) => ({
  ...(await original<typeof import("../../ipc/client")>()),
  onJobEvent: vi.fn(async (h: (e: unknown) => void) => {
    handler = h;
    return () => {};
  }),
  submitJob: vi.fn(async () => `job-${++nextJob}`),
  sessionOpen: vi.fn(),
  sessionApply: vi.fn(async () => `job-${++nextJob}`),
  sessionStatus: vi.fn(),
  sessionClose: vi.fn(async () => undefined),
  pageText: vi.fn(async () => ({ lines: [], truncated: false })),
  pageBlocks: vi.fn(async () => ({ blocks: [], truncated: false, rotated: false })),
  openPath: vi.fn(async () => undefined),
  revealInFolder: vi.fn(async () => undefined),
  openDocument: vi.fn(),
  closeDocument: vi.fn(async () => undefined),
  saveSignatureImage: vi.fn(async () => `C:/tmp/sp-docops-sig-${++nextSig}/firma.png`),
  listAnnotations: vi.fn(async () => []),
  cleanSignaturePhoto: vi.fn(async () => ({ data_url: "data:image/png;base64,TElNUElB", width: 300, height: 100 })),
  setUnsavedChanges: vi.fn(async () => undefined),
  closeDiscardingChanges: vi.fn(async () => undefined),
  onCloseRequested: vi.fn(async (h: () => void) => {
    closeHandler = h;
    return () => {
      if (closeHandler === h) closeHandler = undefined;
    };
  }),
}));
vi.mock("./images", () => ({
  loadImage: vi.fn(async () => ({ url: "data:image/png;base64,VISTA", width: 400, height: 200 })),
}));

import { cleanSignaturePhoto, closeDiscardingChanges, listAnnotations, openDocument, pageBlocks, pageText, saveSignatureImage, sessionOpen, sessionStatus, setUnsavedChanges, submitJob } from "../../ipc/client";
import { pickFiles, pickFolder, pickPdfs } from "../../ipc/native";
import type { DocInfo } from "../../ipc/types";
import { useCapabilities } from "../capabilities/store";
import { handleDrop } from "../home/drop";
import { useNav } from "../home/nav";
import { useJobs } from "../jobs/store";
import { openFromSystem } from "../viewer/openFiles";
import { useViewer } from "../viewer/store";
import { useOrganize } from "../organize/store";
import { SessionBar } from "../session/SessionBar";
import { endSession, startSession, useSession } from "../session/store";
import { loadImage } from "./images";
import { EditScreen } from "./EditScreen";
import { SignScreen } from "./SignScreen";
import { chooseStamp, useEditor } from "./store";

const doc = (path: string): DocInfo => ({
  doc_id: `doc-${path}`,
  name: path.split("/").pop() ?? path,
  page_count: 3,
  pages: Array.from({ length: 3 }, () => [600, 800]),
});

/** El lienzo de jsdom no existe: uno falso que solo mide y da un PNG. */
const PNG = "data:image/png;base64,Rk9UTyBERSBMQSBGSVJNQQ==";
const context = () =>
  new Proxy(
    { measureText: () => ({ width: 300, actualBoundingBoxAscent: 50, actualBoundingBoxDescent: 20 }) } as Record<string, unknown>,
    { get: (t, k: string) => t[k] ?? (() => undefined), set: () => true },
  );

beforeEach(() => {
  nextJob = 0;
  nextSig = 0;
  vi.mocked(submitJob).mockClear();
  vi.mocked(saveSignatureImage).mockClear();
  vi.mocked(cleanSignaturePhoto).mockClear();
  vi.mocked(listAnnotations).mockReset().mockResolvedValue([]);
  vi.mocked(pickFiles).mockReset().mockResolvedValue([]);
  vi.mocked(pickPdfs).mockReset().mockResolvedValue([]);
  vi.mocked(openDocument).mockReset().mockImplementation(async (p) => doc(p));
  vi.mocked(pageText).mockReset().mockResolvedValue({ lines: [], truncated: false });
  vi.mocked(pageBlocks).mockReset().mockResolvedValue({ blocks: [], truncated: false, rotated: false });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(context as never);
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue(PNG);
  useOrganize.getState().reset();
  useEditor.getState().reset();
  useViewer.getState().reset();
  useJobs.getState().reset();
  useCapabilities.setState({ caps: { sources: [], targets: [], pairs: [], engines: [{ id: "qpdf", availability: "ready", detail: null }] } });
  useNav.setState({ screen: "edit", notice: null, jobsOpen: false, leaveGuard: null });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  localStorage.clear();
});

const flush = () => act(() => new Promise<void>((r) => setTimeout(r, 0)));
const button = (name: string | RegExp) => screen.getByRole("button", { name });
async function click(name: string | RegExp) {
  await act(async () => {
    fireEvent.click(button(name));
  });
  await flush();
}
async function drop(paths: string[]) {
  act(() => handleDrop(paths));
  await flush();
}
const type = (label: string | RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const lastSpec = () => vi.mocked(submitJob).mock.calls[vi.mocked(submitJob).mock.calls.length - 1][0];
const done = (id: string) =>
  act(() => handler?.({ kind: "done", id, outcome: { outputs: ["C:/salida.pdf"], engine: "qpdf", engines: ["qpdf"], notices: [] } }));

/** La superficie de la página, de 300 × 400 px en (10, 20): medio píxel por punto. */
function surface(): HTMLElement {
  const el = screen.getByRole("group", { name: /^Página \d+ de/ });
  el.getBoundingClientRect = () => ({ left: 10, top: 20, width: 300, height: 400 }) as DOMRect;
  return el;
}
/** Píxeles de pantalla de un punto de la página. */
const at = (x: number, y: number) => ({ clientX: 10 + x / 2, clientY: 20 + y / 2, button: 0, pointerId: 1 });
function dragOnPage(from: [number, number], to: [number, number]) {
  const el = surface();
  fireEvent.pointerDown(el, at(...from));
  fireEvent.pointerMove(el, at(...to));
  fireEvent.pointerUp(el, at(...to));
}
const elements = () => screen.queryAllByRole("button", { name: /, en x / });
const key = (el: Element, k: string, mods: { ctrlKey?: boolean; shiftKey?: boolean } = {}) => fireEvent.keyDown(el, { key: k, ...mods });

async function tab(name: string) {
  await act(async () => {
    fireEvent.click(screen.getByRole("tab", { name }));
  });
}
/** Abre «Archivo» y elige una de sus opciones. */
async function fileMenu(name: string | RegExp) {
  fireEvent.click(button("Archivo"));
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitem", { name }));
  });
  await flush();
}
/** Editar con un PDF abierto y la pestaña de las herramientas a la vista. */
async function openEdit(path = "C:/a.pdf") {
  render(<EditScreen />);
  await drop([path]);
  await tab("Insertar");
}

describe("Editar", () => {
  it("estados: sin PDF lo pide y avisa de lo que no hace", () => {
    render(<EditScreen />);
    expect(button("Guardar copia")).toBeDisabled();
    expect(screen.getByText("Añade un PDF.")).toBeInTheDocument();
    expect(screen.getByText(/debajo de las anotaciones y los campos de formulario/)).toBeInTheDocument();
    expect(screen.getByText(/no borra lo que hay debajo/)).toBeInTheDocument();
  });

  it("payload exacto de un rectángulo dibujado con el ratón", async () => {
    await openEdit();
    expect(button("Guardar copia")).toBeDisabled();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 260]);
    expect(elements()).toHaveLength(1);
    await click("Guardar copia");
    expect(lastSpec()).toEqual({
      tool: "docops",
      inputs: ["C:/a.pdf"],
      options: {
        op: "edit",
        items: [{ page: 1, element: { type: "rect", at: { x: 100, y: 100, w: 100, h: 160 }, stroke: "#000000", fill: null, width: 2 } }],
      },
      output: "next_to_input",
    });
  });

  it("colocar, mover, redimensionar y borrar solo con el teclado", async () => {
    await openEdit();
    await click("Rectángulo");
    await click("Añadir al centro de la página");
    const [box] = elements();
    expect(box).toHaveFocus();
    expect(box).toHaveAccessibleName("Rectángulo, en x 225, y 370, 150 por 60 puntos");
    key(box, "ArrowRight");
    key(box, "ArrowDown", { shiftKey: true });
    expect(box).toHaveAccessibleName("Rectángulo, en x 226, y 380, 150 por 60 puntos");
    key(box, "ArrowRight", { ctrlKey: true, shiftKey: true });
    key(box, "ArrowUp", { ctrlKey: true });
    expect(box).toHaveAccessibleName("Rectángulo, en x 226, y 380, 160 por 59 puntos");
    key(box, "Delete");
    expect(elements()).toHaveLength(0);
    expect(surface()).toHaveFocus();
    expect(button("Guardar copia")).toBeDisabled();
  });

  it("Intro sobre la página añade el elemento de la herramienta elegida", async () => {
    await openEdit();
    await click("Elipse");
    key(surface(), "Enter");
    expect(elements()[0]).toHaveAccessibleName(/^Elipse/);
  });

  it("también se puede mover arrastrando y escribiendo los números", async () => {
    await openEdit();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    const el = surface();
    fireEvent.pointerDown(elements()[0], at(150, 150));
    fireEvent.pointerMove(el, at(170, 190));
    fireEvent.pointerUp(el, at(170, 190));
    expect(elements()[0]).toHaveAccessibleName("Rectángulo, en x 120, y 140, 100 por 100 puntos");
    type("Posición X", "30");
    type("Ancho", "40");
    expect(elements()[0]).toHaveAccessibleName("Rectángulo, en x 30, y 140, 40 por 100 puntos");
  });

  it("escribir un número cifra a cifra no se corrige a mitad", async () => {
    await openEdit();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    const width = screen.getByLabelText("Ancho");
    fireEvent.focus(width);
    for (const value of ["1", "15", "150"]) fireEvent.change(width, { target: { value } });
    expect(width).toHaveValue("150");
    expect(elements()[0]).toHaveAccessibleName("Rectángulo, en x 100, y 100, 150 por 100 puntos");
    fireEvent.change(width, { target: { value: "2" } });
    fireEvent.blur(width);
    // Al salir se ve lo que de verdad quedó (el mínimo).
    expect(width).toHaveValue("4");
  });

  it("texto, línea y flecha, trazo e imagen repetida: payload exacto", async () => {
    vi.mocked(pickFiles).mockResolvedValue(["C:/foto.png"]);
    await openEdit();
    await click("Texto");
    dragOnPage([60, 40], [60, 40]);
    type("Texto del elemento", "Hola\nmundo");
    await click("Flecha");
    dragOnPage([10, 10], [110, 50]);
    await click("Dibujo");
    dragOnPage([20, 20], [30, 40]);
    await click("Imagen");
    await click("Elegir imagen");
    dragOnPage([100, 300], [100, 300]);
    await click("Imagen");
    dragOnPage([100, 500], [100, 500]);
    await click("Guardar copia");
    const spec = lastSpec();
    expect(spec.inputs).toEqual(["C:/a.pdf", "C:/foto.png"]);
    const image = { type: "image", source: 0 };
    expect((spec.options as { items: unknown }).items).toEqual([
      { page: 1, element: { type: "text", at: expect.objectContaining({ x: 60, y: 40 }), text: "Hola\nmundo", size: 14, color: "#000000" } },
      { page: 1, element: { type: "line", from: [10, 10], to: [110, 50], color: "#000000", width: 2, arrow: true } },
      { page: 1, element: { type: "ink", points: [[20, 20], [30, 40]], color: "#000000", width: 2 } },
      // 400 × 200 px: la proporción se conserva.
      { page: 1, element: { ...image, at: { x: 100, y: 300, w: 200, h: 100 } } },
      { page: 1, element: { ...image, at: { x: 100, y: 500, w: 200, h: 100 } } },
    ]);
  });

  it("tapar y reescribir pone un rectángulo opaco y el texto encima", async () => {
    await openEdit();
    await click("Tapar y reescribir");
    dragOnPage([50, 50], [250, 70]);
    type("Texto del elemento", "Nuevo");
    await click("Guardar copia");
    const items = (lastSpec().options as { items: { element: Record<string, unknown> }[] }).items;
    expect(items.map((i) => i.element.type)).toEqual(["rect", "text"]);
    expect(items[0].element).toEqual({ type: "rect", at: { x: 50, y: 50, w: 200, h: 20 }, stroke: null, fill: "#ffffff", width: 0 });
    expect(items[1].element).toMatchObject({ text: "Nuevo", at: { x: 50, y: 50 } });
  });

  it("dice por qué no se puede aplicar", async () => {
    await openEdit();
    await click("Texto");
    dragOnPage([60, 40], [60, 40]);
    type("Texto del elemento", "   ");
    expect(button("Guardar copia")).toBeDisabled();
    expect(screen.getByText("Escribe algo en cada texto o bórralo.")).toBeInTheDocument();
    type("Texto del elemento", "a".repeat(5001));
    expect(screen.getByText("Cada texto admite hasta 5000 caracteres.")).toBeInTheDocument();
    type("Texto del elemento", "bien");
    expect(button("Guardar copia")).toBeEnabled();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    fireEvent.click(screen.getByRole("checkbox", { name: "Borde" }));
    expect(screen.getByText("Cada forma necesita borde o relleno.")).toBeInTheDocument();
  });

  it("una imagen soltada queda lista para colocarla", async () => {
    await openEdit();
    await drop(["C:/sello.png"]);
    expect(screen.getByRole("button", { name: "Imagen" })).toHaveAttribute("aria-pressed", "true");
    await click("Añadir al centro de la página");
    expect(elements()[0]).toHaveAccessibleName("Imagen sello.png, en x 200, y 350, 200 por 100 puntos");
    await click("Guardar copia");
    expect(lastSpec().inputs).toEqual(["C:/a.pdf", "C:/sello.png"]);
  });

  it("un texto largo pegado al borde derecho no salta al moverlo en vertical", async () => {
    await openEdit();
    await click("Texto");
    dragOnPage([560, 40], [560, 40]);
    type("Texto del elemento", "a".repeat(2600));
    key(screen.getByRole("textbox", { name: "Escribir el texto" }), "Escape");
    const [text] = elements();
    key(text, "ArrowDown", { shiftKey: true });
    fireEvent.pointerDown(text, at(570, 55));
    fireEvent.pointerMove(surface(), at(570, 75));
    fireEvent.pointerUp(surface(), at(570, 75));
    type("Posición Y", "100");
    await click("Guardar copia");
    const [item] = (lastSpec().options as { items: { element: { at: { x: number; y: number; w: number; h: number } } }[] }).items;
    expect(item.element.at).toMatchObject({ x: 560, y: 100 });
    // Rust no admite medidas de más de 20 000 puntos.
    expect(item.element.at.w).toBe(20_000);
    expect(item.element.at.h).toBeLessThanOrEqual(20_000);
  });

  it("redimensionar con el tirador; una imagen conserva su proporción", async () => {
    await openEdit();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    const handle = () => elements()[elements().length - 1].querySelector("[data-handle]")!;
    const pull = (from: [number, number], to: [number, number]) => {
      fireEvent.pointerDown(handle(), at(...from));
      fireEvent.pointerMove(surface(), at(...to));
      fireEvent.pointerUp(surface(), at(...to));
    };
    pull([200, 200], [240, 300]);
    expect(elements()[0]).toHaveAccessibleName("Rectángulo, en x 100, y 100, 140 por 200 puntos");
    await drop(["C:/sello.png"]);
    await click("Añadir al centro de la página");
    pull([400, 450], [440, 450]);
    expect(elements()[1]).toHaveAccessibleName("Imagen sello.png, en x 200, y 350, 240 por 120 puntos");
  });

  it("si una imagen tarda, gana la última elegida", async () => {
    let finish: () => void = () => {};
    const image = { url: "data:image/png;base64,VISTA", width: 10, height: 10 };
    vi.mocked(loadImage).mockImplementationOnce(() => new Promise((r) => (finish = () => r(image))));
    const slow = chooseStamp("C:/lenta.png");
    await chooseStamp("C:/rapida.png");
    finish();
    await slow;
    expect(useEditor.getState().stamp?.path).toBe("C:/rapida.png");
    vi.mocked(loadImage).mockImplementationOnce(() => new Promise((r) => (finish = () => r(image))));
    const late = chooseStamp("C:/tarde.png");
    act(() => useEditor.getState().reset());
    finish();
    await late;
    expect(useEditor.getState().stamp).toBeNull();
  });

  it("cada página tiene sus elementos y el payload lleva la suya", async () => {
    await openEdit();
    await click("Rectángulo");
    dragOnPage([10, 10], [50, 50]);
    await tab("Inicio");
    await click("Página siguiente");
    await tab("Insertar");
    expect(elements()).toHaveLength(0);
    await click("Rectángulo");
    dragOnPage([10, 10], [50, 50]);
    await click("Guardar copia");
    expect((lastSpec().options as { items: { page: number }[] }).items.map((i) => i.page)).toEqual([1, 2]);
  });

  it("envía la contraseña del PDF y no lo que no hace falta", async () => {
    const { SpError } = await import("../../ipc/client");
    vi.mocked(openDocument).mockImplementation(async (p, password) => {
      if (password !== "clave") throw new SpError({ code: "password", message: "Protegido.", detail: null });
      return doc(p);
    });
    await openEdit();
    type("Introduce la contraseña", "clave");
    await click("Abrir");
    await click("Rectángulo");
    dragOnPage([10, 10], [50, 50]);
    await click("Guardar copia");
    expect((lastSpec().options as { password?: string }).password).toBe("clave");
  });
});

describe("cambios sin aplicar", () => {
  async function withOne() {
    await openEdit();
    await click("Rectángulo");
    dragOnPage([10, 10], [50, 50]);
  }
  const dialog = () => screen.queryByRole("alertdialog");

  it("pending_elements_ask_before_discard", async () => {
    const confirm = vi.spyOn(window, "confirm");
    await withOne();
    act(() => useNav.getState().go("home"));
    expect(useNav.getState().screen).toBe("edit");
    expect(dialog()).toHaveTextContent("Tienes cambios sin aplicar");
    expect(button("Seguir editando")).toHaveFocus();
    // El foco no sale del diálogo.
    key(button("Seguir editando"), "Tab", { shiftKey: true });
    expect(button("Descartar cambios")).toHaveFocus();
    key(button("Descartar cambios"), "Escape");
    expect(dialog()).toBeNull();
    expect(elements()).toHaveLength(1);
    act(() => useNav.getState().go("viewer"));
    await click("Descartar cambios");
    expect(useNav.getState().screen).toBe("viewer");
    expect(useEditor.getState().items).toEqual([]);
    expect(confirm).not.toHaveBeenCalled();
  });

  it("switching_pdf_resets", async () => {
    await withOne();
    await drop(["C:/b.pdf"]);
    // Hasta que se confirme, sigue el PDF de antes con sus elementos.
    expect(useOrganize.getState().lists.edit[0].path).toBe("C:/a.pdf");
    expect(dialog()).not.toBeNull();
    await click("Descartar cambios");
    expect(useOrganize.getState().lists.edit[0].path).toBe("C:/b.pdf");
    expect(elements()).toHaveLength(0);
    expect(button("Guardar copia")).toBeDisabled();
    expect(submitJob).not.toHaveBeenCalled();
  });

  it("«Elegir PDF» solo pregunta si de verdad se elige otro", async () => {
    await withOne();
    await fileMenu(/Abrir otro PDF/);
    expect(dialog()).toBeNull();
    vi.mocked(pickPdfs).mockResolvedValue(["c:/A.pdf"]);
    await fileMenu(/Abrir otro PDF/);
    expect(dialog()).toBeNull();
    vi.mocked(pickPdfs).mockResolvedValue(["C:/b.pdf"]);
    await fileMenu(/Abrir otro PDF/);
    expect(dialog()).not.toBeNull();
    expect(useOrganize.getState().lists.edit[0].path).toBe("C:/a.pdf");
    await click("Seguir editando");
    expect(elements()).toHaveLength(1);
    await fileMenu(/Abrir otro PDF/);
    await click("Descartar cambios");
    expect(useOrganize.getState().lists.edit[0].path).toBe("C:/b.pdf");
    expect(elements()).toHaveLength(0);
  });

  it("el diálogo sigue respondiendo a Escape y Tab tras un clic en el fondo", async () => {
    await withOne();
    act(() => useNav.getState().go("home"));
    const backdrop = dialog()!.parentElement!;
    // El clic en el fondo no se lleva el foco.
    expect(fireEvent.mouseDown(backdrop)).toBe(false);
    // Y si se perdiera, el teclado sigue valiendo.
    (document.activeElement as HTMLElement).blur();
    key(document.body, "Tab");
    expect(button("Seguir editando")).toHaveFocus();
    (document.activeElement as HTMLElement).blur();
    key(document.body, "Escape");
    expect(dialog()).toBeNull();
  });

  it("abrir un PDF desde fuera pregunta y no pierde su aviso", async () => {
    await withOne();
    // El aviso llega antes que los archivos (como en `listenOpenFiles`).
    act(() => useNav.getState().setNotice("Un archivo no se pudo abrir."));
    act(() => openFromSystem(["C:/fuera.pdf"], "Un archivo no se pudo abrir."));
    await flush();
    expect(dialog()).not.toBeNull();
    expect(useNav.getState().screen).toBe("edit");
    await click("Descartar cambios");
    expect(useNav.getState().screen).toBe("viewer");
    expect(useNav.getState().notice).toBe("Un archivo no se pudo abrir.");
  });

  it("cerrar la ventana con cambios pregunta en la app, y sin cambios no se detiene", async () => {
    const confirm = vi.spyOn(window, "confirm");
    vi.mocked(setUnsavedChanges).mockClear();
    vi.mocked(closeDiscardingChanges).mockClear();
    const lastSent = () => vi.mocked(setUnsavedChanges).mock.lastCall?.[0];
    await withOne();
    // Rust sabe que hay cambios: así detiene el cierre.
    expect(lastSent()).toBe(true);
    expect(closeHandler).toBeDefined();

    // La página responde enseguida: así Rust sabe que no está colgada.
    vi.mocked(setUnsavedChanges).mockClear();
    act(() => closeHandler?.());
    expect(vi.mocked(setUnsavedChanges).mock.calls).toEqual([[true]]);
    expect(dialog()).toHaveTextContent("Tienes cambios sin aplicar");
    await click("Seguir editando");
    expect(closeDiscardingChanges).not.toHaveBeenCalled();
    expect(elements()).toHaveLength(1);

    act(() => closeHandler?.());
    await click("Descartar cambios");
    expect(closeDiscardingChanges).toHaveBeenCalledTimes(1);
    expect(confirm).not.toHaveBeenCalled();
    // Ya sin cambios: Rust deja cerrar sin preguntar.
    expect(lastSent()).toBe(false);
  });

  it("al salir de la pantalla Rust deja de detener el cierre", async () => {
    vi.mocked(setUnsavedChanges).mockClear();
    await withOne();
    expect(vi.mocked(setUnsavedChanges).mock.lastCall?.[0]).toBe(true);
    cleanup();
    expect(vi.mocked(setUnsavedChanges).mock.lastCall?.[0]).toBe(false);
    expect(closeHandler).toBeUndefined();
  });

  it("abrir desde fuera no abre pestañas hasta confirmar, y no olvida una apertura anterior", async () => {
    await withOne();
    const opened = () => vi.mocked(openDocument).mock.calls.map((c) => c[0]).filter((p) => p !== "C:/a.pdf");
    act(() => openFromSystem(["C:/uno.pdf"]));
    await flush();
    await click("Seguir editando");
    expect(useNav.getState().screen).toBe("edit");
    expect(useViewer.getState().tabs).toHaveLength(0);
    expect(opened()).toEqual([]);

    // Dos aperturas mientras el diálogo espera: se hacen las dos.
    act(() => openFromSystem(["C:/uno.pdf"]));
    act(() => openFromSystem(["C:/dos.pdf"]));
    await flush();
    expect(opened()).toEqual([]);
    await click("Descartar cambios");
    expect(useNav.getState().screen).toBe("viewer");
    expect(opened()).toEqual(["C:/uno.pdf", "C:/dos.pdf"]);
  });

  it("soltar algo que lleva a otra pantalla conserva su aviso al confirmar", async () => {
    await withOne();
    // Sin capacidades cargadas se usan las extensiones conocidas.
    act(() => useCapabilities.setState({ caps: null }));
    await drop(["C:/carta.docx", "C:/raro.xyz"]);
    await click("Descartar cambios");
    expect(useNav.getState().screen).toBe("to-pdf");
    expect(useNav.getState().notice).toContain("todavía no se puede abrir");
  });

  it("pasar de Editar a Firmar pregunta y no arrastra los elementos", async () => {
    function Screens() {
      const current = useNav((s) => s.screen);
      return current === "sign" ? <SignScreen /> : current === "edit" ? <EditScreen /> : <p>Fuera</p>;
    }
    render(<Screens />);
    await drop(["C:/a.pdf"]);
    await tab("Insertar");
    await click("Rectángulo");
    dragOnPage([10, 10], [50, 50]);
    act(() => useNav.getState().go("sign"));
    expect(screen.getByRole("button", { name: "Guardar copia" })).toBeInTheDocument();
    await click("Descartar cambios");
    expect(button("Firmar PDF")).toBeDisabled();
    expect(useEditor.getState().items).toEqual([]);
    // La pantalla nueva retiene la salida igual que la anterior.
    expect(useNav.getState().leaveGuard).not.toBeNull();
    await drop(["C:/b.pdf"]);
    fireEvent.click(screen.getByRole("radio", { name: "Escribir" }));
    type("Tu nombre", "Ana");
    await click("Usar esta firma");
    await click("Añadir al centro de la página");
    act(() => useNav.getState().go("edit"));
    expect(dialog()).not.toBeNull();
    await click("Descartar cambios");
    expect(button("Guardar copia")).toBeDisabled();
    expect(useEditor.getState().items).toEqual([]);
    expect(useEditor.getState().stamp).toBeNull();
  });

  it("quitar el PDF también pregunta; volver a soltar el mismo, no", async () => {
    await withOne();
    await drop(["C:/a.pdf"]);
    expect(dialog()).toBeNull();
    await fileMenu("Cerrar PDF");
    expect(dialog()).not.toBeNull();
    await click("Seguir editando");
    expect(elements()).toHaveLength(1);
  });

  it("aunque el almacén cambie de PDF por otro lado, los elementos no lo siguen", async () => {
    await withOne();
    act(() => void useOrganize.getState().add("edit", ["C:/c.pdf"]));
    await flush();
    expect(useEditor.getState().items).toEqual([]);
  });

  it("ya aplicados, salir no pregunta; si se vuelve a cambiar, sí", async () => {
    await withOne();
    await click("Guardar copia");
    act(() => useNav.getState().go("home"));
    expect(dialog()).not.toBeNull();
    await click("Seguir editando");
    done("job-1");
    await flush();
    expect(screen.getByText("Listo · salida.pdf")).toBeInTheDocument();
    key(elements()[0], "ArrowRight");
    act(() => useNav.getState().go("home"));
    expect(dialog()).not.toBeNull();
    await click("Seguir editando");
    await click("Guardar copia");
    done("job-2");
    await flush();
    act(() => useNav.getState().go("home"));
    expect(useNav.getState().screen).toBe("home");
  });

  it("sin elementos no pregunta", async () => {
    await openEdit();
    act(() => useNav.getState().go("home"));
    expect(useNav.getState().screen).toBe("home");
  });
});

describe("Editar: espacio de trabajo", () => {
  const xOf = (el: Element) => Number(/en x (\d+)/.exec(el.getAttribute("aria-label") ?? "")?.[1]);
  async function withBox() {
    await openEdit();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    await tab("Inicio");
  }

  it("tiene la cinta con Archivo, pestañas y grupos, las miniaturas y la página a todo el hueco", async () => {
    await openEdit();
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Editar PDF");
    expect(button("Archivo")).toBeInTheDocument();
    expect(screen.getAllByRole("tab").map((t) => t.textContent)).toEqual(["Inicio", "Insertar", "Página", "Proteger", "Vista", "Finalizar"]);
    expect(screen.getByRole("group", { name: "Historial" })).toBeInTheDocument();
    expect(screen.getByRole("group", { name: "Vista" })).toBeInTheDocument();
    await tab("Inicio");
    for (const name of ["Páginas", "Portapapeles", "Organizar"]) expect(screen.getByRole("group", { name })).toBeInTheDocument();
    expect(within(screen.getByRole("navigation", { name: "Páginas" })).getAllByRole("button")).toHaveLength(3);
    // La página ya no trae su barra: el zoom y las páginas están en la cinta.
    expect(screen.queryByRole("toolbar", { name: "Página y zoom" })).toBeNull();
  });

  it("las miniaturas y la cinta cambian de página", async () => {
    await openEdit();
    await click("Página 3");
    expect(surface()).toHaveAccessibleName("Página 3 de 3");
    expect(button("Página 3")).toHaveAttribute("aria-current", "page");
    await tab("Inicio");
    expect(button("Página siguiente")).toBeDisabled();
    await click("Página anterior");
    expect(surface()).toHaveAccessibleName("Página 2 de 3");
  });

  it("deshacer y rehacer, con los botones y con Ctrl+Z / Ctrl+Y", async () => {
    await openEdit();
    expect(button("Deshacer")).toBeDisabled();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    expect(button("Rehacer")).toBeDisabled();
    await click("Deshacer");
    expect(elements()).toHaveLength(0);
    await click("Rehacer");
    expect(elements()).toHaveLength(1);
    key(document.body, "z", { ctrlKey: true });
    expect(elements()).toHaveLength(0);
    key(document.body, "y", { ctrlKey: true });
    expect(elements()).toHaveLength(1);
    key(document.body, "z", { ctrlKey: true });
    key(document.body, "Z", { ctrlKey: true, shiftKey: true });
    expect(elements()).toHaveLength(1);
  });

  it("dentro de un campo de texto, Ctrl+Z es del campo", async () => {
    await withBox();
    key(screen.getByLabelText("Ancho"), "z", { ctrlKey: true });
    expect(elements()).toHaveLength(1);
  });

  it("copiar y pegar, cortar y duplicar; lo pegado queda desplazado y elegido", async () => {
    await withBox();
    expect(button("Pegar")).toBeDisabled();
    await click("Copiar");
    await click("Pegar");
    expect(elements().map(xOf)).toEqual([100, 112]);
    expect(elements()[1]).toHaveAttribute("aria-pressed", "true");
    await click("Pegar");
    expect(elements().map(xOf)).toEqual([100, 112, 124]);
    await click("Cortar");
    expect(elements().map(xOf)).toEqual([100, 112]);
    expect(button("Copiar")).toBeDisabled();
    fireEvent.click(elements()[0]);
    await click("Duplicar");
    expect(elements().map(xOf)).toEqual([100, 112, 112]);
    key(document.body, "c", { ctrlKey: true });
    key(document.body, "v", { ctrlKey: true });
    expect(elements()).toHaveLength(4);
    key(document.body, "d", { ctrlKey: true });
    expect(elements()).toHaveLength(5);
    key(document.body, "x", { ctrlKey: true });
    expect(elements()).toHaveLength(4);
  });

  it("con texto de la página seleccionado, Ctrl+C es de la selección", async () => {
    await withBox();
    vi.spyOn(window, "getSelection").mockReturnValue({ toString: () => "texto elegido" } as Selection);
    key(document.body, "c", { ctrlKey: true });
    expect(useEditor.getState().clipboard).toBeNull();
  });

  it("lo pegado en una página más pequeña queda dentro de ella", async () => {
    vi.mocked(openDocument).mockImplementation(async (p) => ({ ...doc(p), pages: [[600, 800], [300, 400], [600, 800]] }));
    await openEdit();
    await click("Rectángulo");
    dragOnPage([450, 600], [550, 700]);
    await tab("Inicio");
    await click("Copiar");
    await click("Página siguiente");
    await click("Pegar");
    const pasted = useEditor.getState().items[1].element;
    expect(pasted).toMatchObject({ at: { x: 200, y: 300, w: 100, h: 100 } });
  });

  it("con el foco en una casilla, Ctrl+Z deshace", async () => {
    await withBox();
    const fill = screen.getByRole("checkbox", { name: "Relleno" });
    fireEvent.click(fill);
    expect(fill).toBeChecked();
    key(fill, "z", { ctrlKey: true });
    expect(screen.getByRole("checkbox", { name: "Relleno" })).not.toBeChecked();
  });

  it("arrastrar un elemento es un solo paso de deshacer, aunque se pare a mitad", async () => {
    await withBox();
    const el = surface();
    fireEvent.pointerDown(elements()[0], at(150, 150));
    fireEvent.pointerMove(el, at(170, 150));
    await new Promise((r) => setTimeout(r, 450));
    fireEvent.pointerMove(el, at(190, 150));
    fireEvent.pointerUp(el, at(190, 150));
    expect(elements().map(xOf)).toEqual([140]);
    await click("Deshacer");
    expect(elements().map(xOf)).toEqual([100]);
  });

  it("pegar en otra página lo pone en esa", async () => {
    await withBox();
    await click("Copiar");
    await click("Página siguiente");
    await click("Pegar");
    expect(useEditor.getState().items.map((i) => i.page)).toEqual([1, 2]);
  });

  it("traer al frente y enviar al fondo cambian el orden que se envía", async () => {
    await withBox();
    await tab("Insertar");
    await click("Elipse");
    dragOnPage([300, 300], [400, 400]);
    await tab("Inicio");
    await click("Enviar al fondo");
    await click("Guardar copia");
    const types = () => (lastSpec().options as { items: { element: { type: string } }[] }).items.map((i) => i.element.type);
    expect(types()).toEqual(["ellipse", "rect"]);
    done("job-1");
    await flush();
    await click("Traer al frente");
    await click("Guardar copia");
    expect(types()).toEqual(["rect", "ellipse"]);
  });

  it("bloquear impide mover y borrar hasta desbloquear", async () => {
    await withBox();
    await click("Bloquear");
    const [box] = elements();
    expect(box).toHaveAccessibleName(/^Rectángulo \(bloqueado\)/);
    key(box, "ArrowRight");
    key(box, "Delete");
    expect(elements().map(xOf)).toEqual([100]);
    expect(button("Borrar")).toBeDisabled();
    expect(screen.queryByLabelText("Posición X")).toBeNull();
    expect(button("Bloquear")).toHaveAttribute("aria-pressed", "true");
    await click("Bloquear");
    key(elements()[0], "ArrowRight");
    expect(elements().map(xOf)).toEqual([101]);
    await click("Borrar");
    expect(elements()).toHaveLength(0);
  });

  it("el zoom está en la cinta", async () => {
    await openEdit();
    expect(surface().style.width).toBe("600px");
    await click("Aumentar zoom");
    // 600 pt al 125 %.
    expect(surface().style.width).toBe("1000px");
    await click("Ajustar a la ventana");
    expect(surface().style.width).toBe("600px");
  });

  it("la pestaña Vista esconde y enseña los paneles", async () => {
    await openEdit();
    await tab("Vista");
    await click("Miniaturas");
    expect(screen.queryByRole("navigation", { name: "Páginas" })).toBeNull();
    await click("Propiedades");
    expect(screen.queryByRole("complementary", { name: "Propiedades" })).toBeNull();
    await click("Miniaturas");
    expect(screen.getByRole("navigation", { name: "Páginas" })).toBeInTheDocument();
  });

  it("Archivo: guardar copia en una carpeta, y Ctrl+S junto al original", async () => {
    const { pickFolder } = await import("../../ipc/native");
    vi.mocked(pickFolder).mockResolvedValueOnce("D:/salida");
    await withBox();
    await fileMenu(/Guardar copia en/);
    expect(lastSpec().output).toEqual({ folder: "D:/salida" });
    done("job-1");
    await flush();
    key(document.body, "s", { ctrlKey: true });
    await flush();
    expect(vi.mocked(submitJob).mock.calls).toHaveLength(2);
    expect(lastSpec().output).toBe("next_to_input");
  });

  it("si se cancela la carpeta, no se guarda nada", async () => {
    await withBox();
    await fileMenu(/Guardar copia en/);
    expect(submitJob).not.toHaveBeenCalled();
  });

  it("la barra de estado dice el resultado y el error", async () => {
    await withBox();
    expect(screen.getByRole("contentinfo")).toHaveTextContent("1 elemento sin guardar");
    await click("Guardar copia");
    done("job-1");
    await flush();
    expect(screen.getByRole("contentinfo")).toHaveTextContent("Listo · salida.pdf");
    expect(button("Mostrar en carpeta")).toBeInTheDocument();
    key(elements()[0], "ArrowRight");
    await click("Guardar copia");
    act(() => handler?.({ kind: "failed", id: "job-2", error: { code: "io", message: "Disco lleno.", detail: null } }));
    await flush();
    expect(within(screen.getByRole("contentinfo")).getByRole("alert")).toBeInTheDocument();
  });

  it("sin PDF, Archivo solo ofrece abrir uno", async () => {
    render(<EditScreen />);
    fireEvent.click(button("Archivo"));
    expect(screen.getAllByRole("menuitem").filter((m) => m.getAttribute("aria-disabled") !== "true").map((m) => m.textContent)).toEqual(["Abrir PDF…"]);
  });
});

describe("Editar: fuente y escribir sobre la página", () => {
  const items = () => (lastSpec().options as { items: { element: Record<string, unknown> }[] }).items.map((i) => i.element);
  const inline = () => screen.queryByRole("textbox", { name: "Escribir el texto" });
  async function withText() {
    await openEdit();
    await click("Texto");
    dragOnPage([60, 40], [60, 40]);
    await tab("Inicio");
  }

  it("un texto nuevo se escribe en su sitio; Escape termina y deja el elemento elegido", async () => {
    await withText();
    const box = inline()!;
    expect(box).toHaveFocus();
    expect(box).toHaveValue("Texto");
    fireEvent.change(box, { target: { value: "Hola\nmundo" } });
    expect(screen.getByLabelText("Texto del elemento")).toHaveValue("Hola\nmundo");
    key(box, "Escape");
    expect(inline()).toBeNull();
    expect(elements()[0]).toHaveAccessibleName(/^Texto «Hola/);
    expect(elements()[0]).toHaveAttribute("aria-pressed", "true");
  });

  it("doble clic o Intro sobre un texto lo vuelven a abrir; sobre una forma, no", async () => {
    await withText();
    key(inline()!, "Escape");
    fireEvent.doubleClick(elements()[0]);
    expect(inline()).toHaveFocus();
    fireEvent.blur(inline()!);
    expect(inline()).toBeNull();
    key(elements()[0], "Enter");
    expect(inline()).not.toBeNull();
    key(inline()!, "Escape");
    await tab("Insertar");
    await click("Rectángulo");
    dragOnPage([200, 200], [300, 300]);
    fireEvent.doubleClick(elements()[1]);
    expect(inline()).toBeNull();
  });

  it("mientras se escribe, las teclas son del texto: ni mueven ni borran el elemento", async () => {
    await withText();
    const box = inline()!;
    key(box, "Delete");
    key(box, "ArrowRight");
    key(box, "z", { ctrlKey: true });
    expect(useEditor.getState().items).toHaveLength(1);
    expect(useEditor.getState().items[0].element).toMatchObject({ at: { x: 60, y: 40 } });
  });

  it("el grupo Fuente cambia el texto elegido y viaja en la copia", async () => {
    await withText();
    key(inline()!, "Escape");
    expect(screen.getByRole("group", { name: "Fuente" })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Familia de letra"), { target: { value: "serif" } });
    fireEvent.change(screen.getByLabelText("Tamaño de letra"), { target: { value: "24" } });
    await click("Negrita");
    await click("Cursiva");
    await click("Subrayado");
    await click("Centrar");
    fireEvent.change(screen.getByLabelText("Color del texto"), { target: { value: "#722f38" } });
    expect(button("Negrita")).toHaveAttribute("aria-pressed", "true");
    expect(button("Centrar")).toHaveAttribute("aria-pressed", "true");
    await click("Guardar copia");
    expect(items()[0]).toMatchObject({
      type: "text",
      text: "Texto",
      size: 24,
      color: "#722f38",
      family: "serif",
      bold: true,
      italic: true,
      underline: true,
      align: "center",
    });
  });

  it("un texto sin estilo viaja como antes, sin campos de más", async () => {
    await withText();
    key(inline()!, "Escape");
    await click("Negrita");
    await click("Negrita");
    await click("Guardar copia");
    expect(Object.keys(items()[0]).sort()).toEqual(["at", "color", "size", "text", "type"]);
  });

  it("sin texto elegido, Fuente fija la letra del próximo texto", async () => {
    await openEdit();
    await tab("Inicio");
    fireEvent.change(screen.getByLabelText("Familia de letra"), { target: { value: "mono" } });
    await click("Negrita");
    await tab("Insertar");
    await click("Texto");
    dragOnPage([60, 40], [60, 40]);
    key(inline()!, "Escape");
    expect(useEditor.getState().items[0].element).toMatchObject({ family: "mono", bold: true });
    // Una forma elegida no es texto: Fuente sigue hablando del próximo texto.
    await click("Rectángulo");
    dragOnPage([200, 200], [300, 300]);
    await tab("Inicio");
    expect(screen.getByLabelText("Familia de letra")).toHaveValue("mono");
  });

  it("la letra se ve en la página como se ha elegido", async () => {
    await withText();
    key(inline()!, "Escape");
    fireEvent.change(screen.getByLabelText("Familia de letra"), { target: { value: "serif" } });
    await click("Negrita");
    await click("Subrayado");
    await click("Alinear a la derecha");
    const shown = elements()[0].querySelector<HTMLElement>("[data-text]")!;
    expect(shown.style.fontWeight).toBe("700");
    expect(shown.style.textDecoration).toContain("underline");
    expect(shown.style.textAlign).toBe("right");
    expect(shown.style.fontFamily).toMatch(/Times/);
  });

  it("un texto bloqueado no se abre para escribir ni cambia de letra", async () => {
    await withText();
    key(inline()!, "Escape");
    await click("Bloquear");
    fireEvent.doubleClick(elements()[0]);
    expect(inline()).toBeNull();
    expect(button("Negrita")).toBeDisabled();
  });
});

describe("Editar: páginas", () => {
  const thumbs = () => screen.getAllByRole("button", { name: /^Página \d+/ });
  const sent = () => lastSpec().options as { op: string; pages?: unknown[]; steps?: { op: string; items?: { page: number }[]; images?: number[] }[] };
  const images = () => thumbs().map((t) => t.querySelector("img")?.getAttribute("src") ?? null);

  it("sin tocar las páginas se envía lo de siempre", async () => {
    await openEdit();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    await click("Guardar copia");
    expect(sent().op).toBe("edit");
  });

  it("al cambiar de página por añadir, duplicar o deshacer, no queda elegido nada de otra página", async () => {
    await openEdit();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    expect(useEditor.getState().selectedId).not.toBeNull();
    await click("Añadir página en blanco");
    expect(useEditor.getState().selectedId).toBeNull();
    // Deshacer devuelve las páginas, pero se sigue viendo la 2: el rectángulo de la 1 no queda elegido.
    act(() => useEditor.getState().select(useEditor.getState().items[0].id));
    expect(useEditor.getState().selectedId).toBeNull();
  });

  it("sin PDF no se puede poner marca de agua ni números", async () => {
    render(<EditScreen />);
    await tab("Página");
    expect(button("Marca de agua")).toBeDisabled();
    expect(button("Números de página")).toBeDisabled();
  });

  it("añadir una página en blanco la pone tras la actual y pasa a ella", async () => {
    await openEdit();
    expect(thumbs()).toHaveLength(3);
    const before = images();
    await click("Añadir página en blanco");
    expect(thumbs()).toHaveLength(4);
    expect(thumbs()[1]).toHaveAttribute("aria-current", "page");
    // La nueva no tiene imagen del documento; las demás siguen siendo las suyas.
    expect(images()[1]).toBeNull();
    expect(images()[0]).toBe(before[0]);
    expect(images()[2]).toBe(before[1]);
    expect(before[1]).not.toBe(before[0]);
    expect(thumbs()[1]).toHaveAccessibleName("Página 2, en blanco");
    await click("Guardar copia");
    expect(sent()).toEqual({
      op: "compose",
      pages: [{ source: 0, page: 1 }, { blank: [600, 800] }, { source: 0, page: 2 }, { source: 0, page: 3 }],
      steps: [],
    });
  });

  it("duplicar, quitar y mover; los elementos van con su página", async () => {
    vi.mocked(openDocument).mockImplementation(async (p) => ({ ...doc(p), pages: [[600, 800], [300, 400], [600, 800]] }));
    await openEdit();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    // Página 1 (con su rectángulo) → abajo; queda 2, 1, 3.
    await click("Bajar página");
    expect(thumbs()[1]).toHaveAttribute("aria-current", "page");
    expect(useEditor.getState().items[0].page).toBe(2);
    // Duplicar la actual, con lo que lleva encima: 2, 1, 1, 3.
    await click("Duplicar página");
    expect(thumbs()).toHaveLength(4);
    expect(thumbs()[2]).toHaveAttribute("aria-current", "page");
    expect(elements()).toHaveLength(1);
    expect(useEditor.getState().items.map((i) => i.page)).toEqual([2, 3]);
    // Quitar la primera (la 2 del original).
    fireEvent.click(thumbs()[0]);
    await click("Quitar página");
    expect(thumbs()).toHaveLength(3);
    expect(useEditor.getState().items.map((i) => i.page)).toEqual([1, 2]);
    await click("Guardar copia");
    expect(sent().pages).toEqual([{ source: 0, page: 1 }, { source: 0, page: 1 }, { source: 0, page: 3 }]);
    expect(sent().steps).toHaveLength(1);
    expect(sent().steps![0]).toMatchObject({ op: "edit", images: [] });
    expect(sent().steps![0].items!.map((i) => i.page)).toEqual([1, 2]);
  });

  it("quitar una página con elementos se deshace con ellos; la última no se puede quitar", async () => {
    vi.mocked(openDocument).mockImplementation(async (p) => ({ ...doc(p), page_count: 2, pages: [[600, 800], [600, 800]] }));
    await openEdit();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    await click("Quitar página");
    expect(thumbs()).toHaveLength(1);
    expect(useEditor.getState().items).toHaveLength(0);
    expect(button("Quitar página")).toBeDisabled();
    expect(button("Subir página")).toBeDisabled();
    expect(button("Bajar página")).toBeDisabled();
    await tab("Inicio");
    await click("Deshacer");
    expect(thumbs()).toHaveLength(2);
    expect(useEditor.getState().items).toHaveLength(1);
  });

  it("las imágenes de los elementos viajan con su paso", async () => {
    await openEdit();
    await drop(["C:/sello.png"]);
    await click("Añadir al centro de la página");
    await click("Añadir página en blanco");
    await click("Guardar copia");
    expect(lastSpec().inputs).toHaveLength(2);
    expect(sent().steps![0]).toMatchObject({ op: "edit", images: [0] });
  });

  it("una página en blanco se ve con su tamaño y admite elementos", async () => {
    await openEdit();
    await click("Añadir página en blanco");
    expect(screen.getByRole("group", { name: "Página 2 de 4" })).toBeInTheDocument();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    expect(useEditor.getState().items[0].page).toBe(2);
  });
});

describe("Editar: marca de agua y números en la misma copia", () => {
  const sent = () => lastSpec().options as { op: string; pages?: unknown[]; steps: Record<string, unknown>[] };
  const MARK = { op: "watermark", content: { kind: "text", text: "BORRADOR", size_pt: 48, ink: "gray" }, layout: "center", angle: 45, opacity: 30 };
  const NUMBERS = { op: "page_numbers", position: "bottom_center", margin: "medium", format: "number", start: 1 };
  async function withMark(text = "BORRADOR") {
    await tab("Página");
    await click("Marca de agua");
    type("Texto de la marca", text);
  }

  it("la marca de agua se configura en el panel, se ve en la página y viaja como paso", async () => {
    await openEdit();
    await withMark();
    expect(button("Marca de agua")).toHaveAttribute("aria-pressed", "true");
    expect(document.querySelector("[data-watermark]")).toHaveTextContent("BORRADOR");
    await click("Guardar copia");
    expect(sent()).toEqual({ op: "compose", steps: [MARK] });
    expect(lastSpec().inputs).toEqual(["C:/a.pdf"]);
  });

  it("sin texto, la marca no deja guardar y dice por qué", async () => {
    await openEdit();
    await tab("Página");
    await click("Marca de agua");
    expect(button("Guardar copia")).toBeDisabled();
    expect(screen.getByText("Escribe el texto de la marca de agua.")).toBeInTheDocument();
  });

  it("edita, numera y comprime al final sin generar resultados intermedios", async () => {
    await openEdit();
    await tab("Finalizar");
    const level = () => screen.getByRole("combobox", { name: "Compresión" });
    fireEvent.change(level(), { target: { value: "strong" } });
    await click("Deshacer");
    expect(level()).toHaveValue("none");
    await click("Rehacer");
    expect(level()).toHaveValue("strong");
    await tab("Página");
    await click("Números de página");
    expect(submitJob).not.toHaveBeenCalled();
    await click("Guardar copia");
    expect(sent()).toEqual({ op: "compose", steps: [NUMBERS, { op: "compress", level: "strong" }] });
    expect(submitJob).toHaveBeenCalledTimes(1);
  });

  it("Finalizar permite elegir destino y cancelar sin perder el borrador", async () => {
    const { pickFolder } = await import("../../ipc/native");
    vi.mocked(pickFolder).mockResolvedValueOnce(null).mockResolvedValueOnce("D:/salida");
    await openEdit();
    await tab("Finalizar");
    fireEvent.change(screen.getByRole("combobox", { name: "Compresión" }), { target: { value: "normal" } });
    await click("Guardar en otra carpeta…");
    expect(submitJob).not.toHaveBeenCalled();
    await click("Guardar en otra carpeta…");
    expect(lastSpec().output).toEqual({ folder: "D:/salida" });
    expect(sent()).toEqual({ op: "compose", steps: [{ op: "compress", level: "normal" }] });
  });

  it("si falla la compresión se puede quitar y volver a guardar la numeración", async () => {
    await openEdit();
    await tab("Página");
    await click("Números de página");
    await tab("Finalizar");
    fireEvent.change(screen.getByRole("combobox", { name: "Compresión" }), { target: { value: "normal" } });
    await click("Guardar copia");
    act(() => handler?.({ kind: "failed", id: "job-1", error: { code: "unsupported", message: "No se redujo.", detail: null } }));
    await click("Quitar compresión y conservar los cambios");
    await click("Guardar copia");
    expect(sent()).toEqual({ op: "compose", steps: [NUMBERS] });
  });

  it("los números de página viajan como paso y se ven en la página", async () => {
    await openEdit();
    await tab("Página");
    await click("Números de página");
    expect(document.querySelector("[data-page-number]")).toHaveTextContent("1");
    fireEvent.click(screen.getByRole("radio", { name: "3 de 12" }));
    expect(document.querySelector("[data-page-number]")).toHaveTextContent("1 de 3");
    await click("Guardar copia");
    expect(sent()).toEqual({ op: "compose", steps: [{ ...NUMBERS, format: "of_total" }] });
  });

  it("elementos, marca y números van en ese orden, con las páginas delante", async () => {
    await openEdit();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 200]);
    await click("Añadir página en blanco");
    await withMark();
    await click("Números de página");
    await click("Guardar copia");
    expect(sent().pages).toHaveLength(4);
    expect(sent().steps.map((step) => step.op)).toEqual(["edit", "watermark", "page_numbers"]);
    expect(sent().steps[1]).toEqual(MARK);
    expect(sent().steps[2]).toEqual(NUMBERS);
  });

  it("quitarlos los deja como estaban; deshacer también cuenta", async () => {
    await openEdit();
    await withMark();
    await click("Quitar marca de agua");
    expect(button("Marca de agua")).toHaveAttribute("aria-pressed", "false");
    expect(document.querySelector("[data-watermark]")).toBeNull();
    expect(button("Guardar copia")).toBeDisabled();
    await click("Números de página");
    expect(button("Números de página")).toHaveAttribute("aria-pressed", "true");
    await tab("Inicio");
    await click("Deshacer");
    expect(document.querySelector("[data-page-number]")).toBeNull();
    await click("Deshacer");
    expect(document.querySelector("[data-watermark]")).toHaveTextContent("BORRADOR");
  });

  it("una marca o unos números sin guardar piden confirmación al cerrar el PDF", async () => {
    await openEdit();
    await withMark();
    await fileMenu("Cerrar PDF");
    expect(screen.getByRole("alertdialog")).toBeInTheDocument();
  });
});

describe("Editar: marcar el texto seleccionado", () => {
  const WORDS = {
    lines: [
      [
        { text: "Hola", x: 100, y: 100, w: 40, h: 12 },
        { text: "mundo", x: 145, y: 100, w: 50, h: 12 },
        { text: "cruel", x: 200, y: 101, w: 45, h: 12 },
      ],
      [{ text: "Adiós", x: 100, y: 120, w: 48, h: 12 }],
    ],
    truncated: false,
  };
  const words = () => [...document.querySelectorAll<HTMLElement>("[data-word]")];
  /** Selecciona de la palabra `from` a la `to` (en orden de lectura), las dos incluidas. */
  function selectWords(from: number, to: number) {
    const range = document.createRange();
    range.setStartBefore(words()[from]);
    range.setEndAfter(words()[to]);
    const selection = window.getSelection()!;
    selection.removeAllRanges();
    selection.addRange(range);
  }
  const sent = () => lastSpec().options as { op: string; steps: Record<string, unknown>[] };
  async function openWithText() {
    vi.mocked(pageText).mockResolvedValue(WORDS);
    await openEdit();
    await waitFor(() => expect(words()).toHaveLength(4));
  }

  it("destacar marca cada línea de la selección, de su primera a su última palabra", async () => {
    await openWithText();
    selectWords(1, 3);
    await click("Destacar texto");
    expect(document.querySelectorAll("[data-mark]")).toHaveLength(1);
    expect(window.getSelection()?.toString()).toBe("");
    await click("Guardar copia");
    expect(sent()).toEqual({
      op: "compose",
      steps: [
        {
          op: "annotate",
          add: [
            {
              page: 1,
              mark: {
                type: "highlight",
                rects: [
                  { x: 145, y: 100, w: 100, h: 13 },
                  { x: 100, y: 120, w: 48, h: 12 },
                ],
                color: "#ffd400",
              },
            },
          ],
          remove: [],
        },
      ],
    });
  });

  it("subrayar, tachar y ondular llevan su tipo y el color elegido", async () => {
    await openWithText();
    fireEvent.change(screen.getByLabelText("Color del marcado"), { target: { value: "#0044cc" } });
    for (const name of ["Subrayar texto", "Tachar texto", "Subrayado ondulado"]) {
      selectWords(0, 0);
      await click(name);
    }
    await click("Guardar copia");
    const add = (sent().steps[0] as { add: { mark: { type: string; color: string; rects: unknown[] } }[] }).add;
    expect(add.map((a) => a.mark.type)).toEqual(["underline", "strikeout", "squiggly"]);
    expect(add.every((a) => a.mark.color === "#0044cc")).toBe(true);
    expect(add[0].mark.rects).toEqual([{ x: 100, y: 100, w: 40, h: 12 }]);
  });

  it("sin texto seleccionado no marca nada y lo dice", async () => {
    await openWithText();
    window.getSelection()?.removeAllRanges();
    await click("Destacar texto");
    expect(document.querySelectorAll("[data-mark]")).toHaveLength(0);
    expect(useNav.getState().notice).toBe("Selecciona primero el texto que quieres marcar.");
    expect(button("Guardar copia")).toBeDisabled();
  });

  it("las marcas se deshacen, se borran por página y van con ella si se mueve", async () => {
    await openWithText();
    selectWords(0, 0);
    await click("Destacar texto");
    selectWords(3, 3);
    await click("Tachar texto");
    expect(document.querySelectorAll("[data-mark]")).toHaveLength(2);
    await tab("Inicio");
    await click("Deshacer");
    expect(document.querySelectorAll("[data-mark]")).toHaveLength(1);
    await click("Bajar página");
    expect(useEditor.getState().marks[0].page).toBe(2);
    await tab("Insertar");
    await click("Quitar marcas de la página");
    expect(useEditor.getState().marks).toHaveLength(0);
    expect(button("Quitar marcas de la página")).toBeDisabled();
  });

  it("van detrás de los elementos, la marca de agua y los números", async () => {
    await openWithText();
    selectWords(0, 0);
    await click("Destacar texto");
    await click("Rectángulo");
    dragOnPage([300, 300], [400, 400]);
    await tab("Página");
    await click("Números de página");
    await click("Guardar copia");
    expect(sent().steps.map((s) => s.op)).toEqual(["edit", "page_numbers", "annotate"]);
  });
});

describe("Editar: el texto que ya trae el PDF", () => {
  const BLOCK = {
    x: 50, y: 100, w: 300, h: 40, text: "El contrato dura 30 días.", size: 12, family: "serif" as const,
    bold: false, italic: true, color: "#112233", align: "justify" as const, line_height: 15, baseline: 9.6,
    glyphs: 21, mixed: false,
  };
  const TITLE = { ...BLOCK, y: 40, h: 20, text: "CONTRATO", family: "sans" as const, bold: true, italic: false, align: "center" as const };
  const sent = () => lastSpec().options as { op: string; steps: Record<string, unknown>[] };
  async function openTool(blocks = [TITLE, BLOCK], rotated = false) {
    vi.mocked(pageBlocks).mockResolvedValue({ blocks, truncated: false, rotated });
    await openEdit();
    await click("Editar texto");
  }
  const paragraph = (start: string) => screen.getByRole("button", { name: new RegExp(`^Editar el párrafo: ${start}`) });
  async function rewrite(start: string, value: string) {
    await act(async () => {
      fireEvent.click(paragraph(start));
    });
    const field = screen.getByRole("textbox", { name: "Texto del párrafo" });
    fireEvent.change(field, { target: { value } });
    return field;
  }

  it("enseña los párrafos de la página y explica qué hace", async () => {
    await openTool();
    expect(pageBlocks).toHaveBeenCalledWith("doc-C:/a.pdf", 0);
    expect(button("Editar texto")).toHaveAttribute("aria-pressed", "true");
    expect(paragraph("CONTRATO")).toBeInTheDocument();
    expect(paragraph("El contrato dura")).toBeInTheDocument();
    expect(screen.getByText(/El texto antiguo se elimina de la copia/)).toBeInTheDocument();
    // Al dejar la herramienta, los párrafos ya no se ofrecen.
    await click("Editar texto");
    expect(screen.queryByRole("button", { name: /^Editar el párrafo/ })).not.toBeInTheDocument();
  });

  it("reescribir un párrafo lo manda en la copia con su caja y su letra", async () => {
    await openTool();
    const field = await rewrite("El contrato dura", "El contrato dura 60 días.");
    expect(field).toHaveValue("El contrato dura 60 días.");
    fireEvent.keyDown(field, { key: "Escape" });
    expect(screen.queryByRole("textbox", { name: "Texto del párrafo" })).not.toBeInTheDocument();
    // Lo nuevo se ve en la página, en lugar de lo viejo.
    expect(document.querySelector("[data-text-edit]")).toHaveTextContent("El contrato dura 60 días.");
    expect(screen.getByText(/1 párrafo editado sin guardar/)).toBeInTheDocument();
    await click("Guardar copia");
    expect(sent()).toEqual({
      op: "compose",
      steps: [
        {
          op: "edit_text",
          edits: [
            {
              page: 1, at: { x: 50, y: 100, w: 300, h: 40 }, text: "El contrato dura 60 días.", glyphs: 21, size: 12, color: "#112233",
              family: "serif", bold: false, italic: true, align: "left", justify: true, line_height: 15, baseline: 9.6,
            },
          ],
        },
      ],
    });
  });

  it("dejar el texto como estaba no cuenta como cambio; vaciarlo quita el párrafo", async () => {
    await openTool();
    await rewrite("CONTRATO", "OTRO");
    expect(useEditor.getState().textEdits).toHaveLength(1);
    fireEvent.change(screen.getByRole("textbox", { name: "Texto del párrafo" }), { target: { value: "CONTRATO" } });
    expect(useEditor.getState().textEdits).toHaveLength(0);
    fireEvent.change(screen.getByRole("textbox", { name: "Texto del párrafo" }), { target: { value: "" } });
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Texto del párrafo" }), { key: "Escape" });
    await click("Guardar copia");
    const edit = (sent().steps[0].edits as Record<string, unknown>[])[0];
    expect(edit).toMatchObject({ text: "", align: "center", justify: false, family: "sans", bold: true });
    // Y se deshace como lo demás.
    act(() => useEditor.getState().undo());
    expect(useEditor.getState().textEdits).toHaveLength(0);
  });

  it("al reescribir un párrafo que mezcla letras avisa de que saldrá con una sola", async () => {
    await openTool([TITLE, { ...BLOCK, mixed: true }]);
    expect(screen.queryByText(/mezcla negritas, tamaños o colores/)).not.toBeInTheDocument();
    await rewrite("El contrato dura", "Otro texto");
    expect(screen.getByText(/mezcla negritas, tamaños o colores/)).toBeInTheDocument();
  });

  it("sin párrafos editables lo dice y ofrece la otra salida", async () => {
    await openTool([]);
    expect(screen.getByText(/Esta página no tiene texto que se pueda editar/)).toHaveTextContent(/Tapar y reescribir/);
  });

  it("en una página con el texto girado lo dice", async () => {
    await openTool([], true);
    expect(screen.getByText(/El texto de esta página va girado/)).toBeInTheDocument();
  });

  it("si no se pueden leer los párrafos, lo dice", async () => {
    vi.mocked(pageBlocks).mockRejectedValue(new Error("x"));
    await openEdit();
    await click("Editar texto");
    expect(screen.getByText(/No se pudo leer el texto de esta página/)).toBeInTheDocument();
  });
});

describe("Editar: redactar en tres niveles", () => {
  const WORDS = {
    lines: [
      [
        { text: "Clave", x: 100, y: 100, w: 40, h: 12 },
        { text: "secreta", x: 145, y: 100, w: 50, h: 12 },
      ],
    ],
    truncated: false,
  };
  const words = () => [...document.querySelectorAll<HTMLElement>("[data-word]")];
  function selectAll() {
    const range = document.createRange();
    range.setStartBefore(words()[0]);
    range.setEndAfter(words()[1]);
    const selection = window.getSelection()!;
    selection.removeAllRanges();
    selection.addRange(range);
  }
  const sent = () => lastSpec().options as { op: string; steps: Record<string, unknown>[] };
  const marks = () => useEditor.getState().marks;
  async function openProtect() {
    vi.mocked(pageText).mockResolvedValue(WORDS);
    await openEdit();
    await waitFor(() => expect(words()).toHaveLength(2));
    await tab("Proteger");
  }

  it("dice en pantalla qué hace cada nivel", async () => {
    await openProtect();
    const help = screen.getByText(/Tapar con una figura no borra nada/);
    expect(help).toHaveTextContent(/marca de redacción .* sigue en el archivo hasta que se aplica/);
    expect(help).toHaveTextContent(/Aplicar la redacción lo elimina para siempre/);
  });

  it("tapar con una figura pone un rectángulo negro (el texto sigue debajo)", async () => {
    await openProtect();
    await click("Tapar con una figura");
    dragOnPage([100, 100], [200, 140]);
    const { element } = useEditor.getState().items[0];
    expect(element).toMatchObject({ type: "rect", fill: "#000000", stroke: null });
  });

  it("marcar el texto seleccionado lo guarda como marca de redacción, sin aplicarla", async () => {
    await openProtect();
    selectAll();
    await click("Marcar para redactar");
    expect(document.querySelectorAll('[data-mark="redact"]')).toHaveLength(1);
    await click("Guardar copia");
    expect(sent()).toEqual({
      op: "compose",
      steps: [{ op: "annotate", add: [{ page: 1, mark: { type: "redact", rects: [{ x: 100, y: 100, w: 95, h: 12 }] } }], remove: [] }],
    });
  });

  it("sin texto seleccionado lo dice; una zona se marca dibujándola", async () => {
    await openProtect();
    window.getSelection()?.removeAllRanges();
    await click("Marcar para redactar");
    expect(useNav.getState().notice).toMatch(/Selecciona primero el texto/);
    await click("Marcar una zona");
    dragOnPage([100, 100], [300, 140]);
    expect(marks()).toHaveLength(1);
    expect(marks()[0].mark.type).toBe("redact");
    expect(useEditor.getState().items).toHaveLength(0);
    expect(button("Marcar una zona")).toHaveAttribute("aria-pressed", "false");
    await click("Quitar marcas de redacción de la página");
    expect(marks()).toHaveLength(0);
  });

  it("aplicar pide confirmación y manda la redacción al final, sin dejarla como anotación", async () => {
    await openProtect();
    expect(button("Aplicar redacción")).toBeDisabled();
    selectAll();
    await click("Marcar para redactar");
    await tab("Insertar");
    selectAll();
    await click("Destacar texto");
    await tab("Proteger");
    await click("Aplicar redacción");
    const dialog = screen.getByRole("alertdialog");
    expect(dialog).toHaveTextContent(/1 marca de redacción/);
    expect(dialog).toHaveTextContent(/página 1/);
    expect(dialog).toHaveTextContent(/no se puede recuperar/);
    // Lo normal: el resto del documento conserva su texto.
    expect(dialog).toHaveTextContent(/El resto del documento conserva su texto/);
    expect(within(dialog).getByRole("checkbox", { name: /Convertir todas las páginas en imagen/ })).not.toBeChecked();
    // Con el diálogo abierto el teclado es suyo: ni se guarda ni se deshace por debajo.
    fireEvent.keyDown(window, { key: "s", ctrlKey: true });
    fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    await act(async () => {});
    expect(submitJob).not.toHaveBeenCalled();
    expect(marks()).toHaveLength(2);
    await act(async () => {
      fireEvent.click(within(dialog).getByRole("button", { name: "Cancelar" }));
    });
    expect(submitJob).not.toHaveBeenCalled();
    await click("Aplicar redacción");
    await act(async () => {
      fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Eliminar para siempre" }));
    });
    expect(sent().steps).toEqual([
      { op: "annotate", add: [{ page: 1, mark: expect.objectContaining({ type: "highlight" }) }], remove: [] },
      { op: "apply_redactions", areas: [{ page: 1, at: { x: 100, y: 100, w: 95, h: 12 } }], keep_text: true },
    ]);
  });

  it("las marcas que ya trae el PDF también se aplican, y se puede pedir la copia solo de imágenes", async () => {
    vi.mocked(listAnnotations).mockResolvedValue([
      { page: 2, index: 0, key: "k", kind: "redact", at: { x: 1, y: 1, w: 5, h: 5 }, text: "", reply: false, pages: [2] },
      { page: 1, index: 0, key: "n", kind: "note", at: { x: 1, y: 1, w: 5, h: 5 }, text: "", reply: false, pages: [1] },
    ]);
    await openProtect();
    await waitFor(() => expect(button("Aplicar redacción")).toBeEnabled());
    expect(listAnnotations).toHaveBeenCalledWith("C:/a.pdf", null);
    await click("Aplicar redacción");
    const dialog = screen.getByRole("alertdialog");
    expect(dialog).toHaveTextContent(/1 marca de redacción que ya traía el PDF/);
    expect(dialog).toHaveTextContent(/página 2/);
    await act(async () => {
      fireEvent.click(within(dialog).getByRole("checkbox", { name: /Convertir todas las páginas en imagen/ }));
    });
    await act(async () => {
      fireEvent.click(within(dialog).getByRole("button", { name: "Eliminar para siempre" }));
    });
    expect(sent()).toEqual({ op: "compose", steps: [{ op: "apply_redactions", areas: [], keep_text: false }] });
  });

  describe("en una sesión", () => {
    const cursor = {
      name: "a.pdf", handle: "sp-session://s/r1/a.pdf", session: "s", revision: "r1",
      busy: false, dirty: false, can_undo: false, can_redo: false,
    };
    beforeEach(async () => {
      vi.mocked(pageText).mockResolvedValue(WORDS);
      vi.mocked(pickPdfs).mockResolvedValue(["C:/a.pdf"]);
      vi.mocked(pickFolder).mockResolvedValue("C:/destino");
      // jsdom no implementa <dialog>.
      HTMLDialogElement.prototype.close ??= () => undefined;
      vi.mocked(sessionOpen).mockResolvedValue(cursor);
      vi.mocked(sessionStatus).mockResolvedValue(cursor);
      await startSession();
    });
    afterEach(async () => {
      cleanup();
      await endSession(true);
    });

    it("redactar exporta una copia: lo pendiente no se da por aplicado ni se puede finalizar sin ello", async () => {
      render(<><SessionBar /><EditScreen /></>);
      await flush();
      expect(button("Finalizar")).toBeEnabled();
      await waitFor(() => expect(words()).toHaveLength(2));
      await tab("Proteger");
      selectAll();
      await click("Marcar para redactar");
      await click("Aplicar redacción");
      await act(async () => {
        fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Eliminar para siempre" }));
      });
      await flush();
      done("job-1");
      await waitFor(() => expect(useSession.getState().waiting).toBe(false));
      expect(marks()).toHaveLength(1);
      expect(button("Finalizar")).toBeDisabled();
      expect(screen.getByText(/sin esa redacción, con los datos visibles/)).toBeInTheDocument();
    });

    it("una revisión nueva conserva la página, el zoom y la pestaña", async () => {
      const first = render(<EditScreen />);
      await flush();
      await click("Página siguiente");
      await click("Aumentar zoom");
      const zoom = useSession.getState().view.zoom;
      expect(zoom).not.toBe("fit");
      await tab("Vista");
      // La app remonta el editor con cada revisión.
      first.unmount();
      render(<EditScreen />);
      await flush();
      expect(useSession.getState().view).toMatchObject({ page: 2, zoom });
      expect(screen.getByRole("tab", { name: "Vista" })).toHaveAttribute("aria-selected", "true");
      expect(screen.getByRole("group", { name: /^Página 2 de/ })).toBeInTheDocument();
    });
  });
});

describe("Firmar", () => {
  async function openSign() {
    useNav.setState({ screen: "sign" });
    const view = render(<SignScreen />);
    await drop(["C:/a.pdf"]);
    return view;
  }
  async function typed() {
    fireEvent.click(screen.getByRole("radio", { name: "Escribir" }));
    type("Tu nombre", "Ana Pérez");
    await click("Usar esta firma");
  }

  it("payload exacto de una firma escrita", async () => {
    await openSign();
    expect(button("Firmar PDF")).toBeDisabled();
    expect(button("Añadir al centro de la página")).toBeDisabled();
    await typed();
    await click("Añadir al centro de la página");
    await click("Firmar PDF");
    expect(saveSignatureImage).toHaveBeenCalledExactlyOnceWith("Rk9UTyBERSBMQSBGSVJNQQ==");
    const spec = lastSpec();
    expect(spec.tool).toBe("docops");
    expect(spec.inputs).toEqual(["C:/a.pdf", "C:/tmp/sp-docops-sig-1/firma.png"]);
    expect(spec.options).toEqual({
      op: "sign",
      items: [{ page: 1, element: { type: "image", source: 0, at: { x: expect.any(Number), y: expect.any(Number), w: 150, h: expect.any(Number) } } }],
    });
  });

  it("firma dibujada en todas las páginas: se guarda una sola vez", async () => {
    await openSign();
    const pad = screen.getByRole("img", { name: /Lienzo para dibujar tu firma/ });
    pad.getBoundingClientRect = () => ({ left: 0, top: 0, width: 600, height: 200 }) as DOMRect;
    expect(button("Usar este dibujo")).toBeDisabled();
    fireEvent.pointerDown(pad, { clientX: 10, clientY: 10, button: 0, pointerId: 1 });
    fireEvent.pointerMove(pad, { clientX: 200, clientY: 80, pointerId: 1 });
    fireEvent.pointerUp(pad, { clientX: 200, clientY: 80, pointerId: 1 });
    await click("Usar este dibujo");
    await click("Añadir al centro de la página");
    await click("Repetir en todas las páginas");
    await click("Firmar PDF");
    expect(saveSignatureImage).toHaveBeenCalledTimes(1);
    const items = (lastSpec().options as { items: { page: number; element: { source: number } }[] }).items;
    expect(items.map((i) => [i.page, i.element.source])).toEqual([[1, 0], [2, 0], [3, 0]]);
  });

  it("firma desde un archivo: viaja su ruta y no se guarda nada", async () => {
    vi.mocked(pickFiles).mockResolvedValue(["C:/firma.png"]);
    await openSign();
    fireEvent.click(screen.getByRole("radio", { name: "Imagen" }));
    await click("Elegir imagen");
    // Tal cual, sin limpiarle el fondo.
    await waitFor(() => expect(cleanSignaturePhoto).toHaveBeenCalled());
    await act(async () => {
      fireEvent.click(screen.getByRole("checkbox", { name: "Limpiar el fondo" }));
    });
    await click("Añadir al centro de la página");
    await click("Firmar PDF");
    expect(saveSignatureImage).not.toHaveBeenCalled();
    expect(lastSpec().inputs).toEqual(["C:/a.pdf", "C:/firma.png"]);
  });

  it("firma desde una foto: se le limpia el fondo y viaja como una firma hecha aquí", async () => {
    vi.mocked(pickFiles).mockResolvedValue(["C:/foto.jpg"]);
    await openSign();
    fireEvent.click(screen.getByRole("radio", { name: "Imagen" }));
    await click("Elegir imagen");
    expect(screen.getByRole("checkbox", { name: "Limpiar el fondo" })).toBeChecked();
    await waitFor(() => expect(cleanSignaturePhoto).toHaveBeenCalledExactlyOnceWith("C:/foto.jpg", 50, "original"));
    await waitFor(() => expect(screen.getByText("Firma elegida: de foto")).toBeInTheDocument());
    await click("Añadir al centro de la página");
    await click("Firmar PDF");
    expect(saveSignatureImage).toHaveBeenCalledExactlyOnceWith("TElNUElB");
    expect(lastSpec().inputs).toEqual(["C:/a.pdf", "C:/tmp/sp-docops-sig-1/firma.png"]);
  });

  it("al terminar de limpiar deja de decir que está limpiando", async () => {
    vi.mocked(pickFiles).mockResolvedValue(["C:/foto.jpg"]);
    await openSign();
    fireEvent.click(screen.getByRole("radio", { name: "Imagen" }));
    await click("Elegir imagen");
    await waitFor(() => expect(screen.getByText("Firma elegida: de foto")).toBeInTheDocument());
    await waitFor(() => expect(screen.queryByText("Limpiando el fondo…")).not.toBeInTheDocument());
  });

  it("volver a «Imagen» no cambia la firma que se eligió después", async () => {
    vi.mocked(pickFiles).mockResolvedValue(["C:/foto.jpg"]);
    await openSign();
    fireEvent.click(screen.getByRole("radio", { name: "Imagen" }));
    await click("Elegir imagen");
    await waitFor(() => expect(screen.getByText("Firma elegida: de foto")).toBeInTheDocument());
    await typed();
    expect(screen.getByText("Firma elegida: escrita")).toBeInTheDocument();
    await act(async () => {
      fireEvent.click(screen.getByRole("radio", { name: "Imagen" }));
    });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 300));
    });
    expect(cleanSignaturePhoto).toHaveBeenCalledTimes(1);
    expect(screen.getByText("Firma elegida: escrita")).toBeInTheDocument();
  });

  it("la sensibilidad y la tinta vuelven a limpiar la foto", async () => {
    vi.mocked(pickFiles).mockResolvedValue(["C:/foto.jpg"]);
    await openSign();
    fireEvent.click(screen.getByRole("radio", { name: "Imagen" }));
    await click("Elegir imagen");
    await waitFor(() => expect(cleanSignaturePhoto).toHaveBeenCalledTimes(1));
    fireEvent.change(screen.getByLabelText("Sensibilidad"), { target: { value: "80" } });
    await waitFor(() => expect(cleanSignaturePhoto).toHaveBeenLastCalledWith("C:/foto.jpg", 80, "original"));
    fireEvent.click(screen.getByRole("radio", { name: "Azul" }));
    await waitFor(() => expect(cleanSignaturePhoto).toHaveBeenLastCalledWith("C:/foto.jpg", 80, "blue"));
  });

  it("si la foto no se puede limpiar, lo dice y queda la imagen tal cual", async () => {
    const { SpError } = await import("../../ipc/client");
    vi.mocked(cleanSignaturePhoto).mockRejectedValueOnce(
      new SpError({ code: "unsupported", message: "No compatible.", detail: "No se ve ninguna firma en la foto: prueba con más sensibilidad.", user_detail: true }),
    );
    vi.mocked(pickFiles).mockResolvedValue(["C:/foto.jpg"]);
    await openSign();
    fireEvent.click(screen.getByRole("radio", { name: "Imagen" }));
    await click("Elegir imagen");
    expect(await screen.findByRole("alert")).toHaveTextContent("No se ve ninguna firma en la foto");
    await click("Añadir al centro de la página");
    await click("Firmar PDF");
    expect(lastSpec().inputs).toEqual(["C:/a.pdf", "C:/foto.jpg"]);
  });

  it("una imagen soltada es la firma", async () => {
    await openSign();
    await drop(["C:/mi-firma.jpg"]);
    await click("Añadir al centro de la página");
    await click("Firmar PDF");
    expect(lastSpec().inputs).toEqual(["C:/a.pdf", "C:/mi-firma.jpg"]);
  });

  it("si no se puede guardar la firma, no se lanza nada", async () => {
    const { SpError } = await import("../../ipc/client");
    vi.mocked(saveSignatureImage).mockRejectedValueOnce(
      new SpError({ code: "too_large", message: "Demasiado grande.", detail: null }),
    );
    await openSign();
    await typed();
    await click("Añadir al centro de la página");
    await click("Firmar PDF");
    expect(submitJob).not.toHaveBeenCalled();
    expect(useNav.getState().notice).toContain("Demasiado grande.");
    expect(button("Firmar PDF")).toBeEnabled();
  });

  it("signature_not_persisted", async () => {
    const view = await openSign();
    await typed();
    await click("Añadir al centro de la página");
    await click("Firmar PDF");
    done("job-1");
    await flush();
    const kept = JSON.stringify([useJobs.getState().jobs, { ...localStorage }, { ...sessionStorage }]);
    expect(kept).not.toContain("Rk9UTyBERSBMQSBGSVJNQQ");
    expect(kept).not.toContain("Ana Pérez");
    view.unmount();
    expect(useEditor.getState().stamp).toBeNull();
    expect(useEditor.getState().items).toEqual([]);
    expect(useNav.getState().leaveGuard).toBeNull();
  });

  it("dice la verdad sobre la copia temporal de la firma", async () => {
    await openSign();
    expect(screen.getByText(/archivo temporal de este equipo que se borra al cerrar Seraphin/)).toBeInTheDocument();
    expect(screen.queryByText(/la firma no se guarda\./)).toBeNull();
  });

  it("avisa de que la firma queda debajo de las anotaciones y no es digital", async () => {
    await openSign();
    expect(screen.getByText(/debajo de las anotaciones y los campos de formulario/)).toBeInTheDocument();
    expect(screen.getByText(/no es una firma digital/)).toBeInTheDocument();
    expect(within(screen.getByRole("radiogroup", { name: "Origen de la firma" })).getAllByRole("radio")).toHaveLength(3);
  });
});
