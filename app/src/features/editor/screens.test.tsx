import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";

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
  openPath: vi.fn(async () => undefined),
  revealInFolder: vi.fn(async () => undefined),
  openDocument: vi.fn(),
  closeDocument: vi.fn(async () => undefined),
  saveSignatureImage: vi.fn(async () => `C:/tmp/sp-docops-sig-${++nextSig}/firma.png`),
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

import { closeDiscardingChanges, openDocument, saveSignatureImage, setUnsavedChanges, submitJob } from "../../ipc/client";
import { pickFiles, pickPdfs } from "../../ipc/native";
import type { DocInfo } from "../../ipc/types";
import { useCapabilities } from "../capabilities/store";
import { handleDrop } from "../home/drop";
import { useNav } from "../home/nav";
import { useJobs } from "../jobs/store";
import { openFromSystem } from "../viewer/openFiles";
import { useViewer } from "../viewer/store";
import { useOrganize } from "../organize/store";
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
  vi.mocked(pickFiles).mockReset().mockResolvedValue([]);
  vi.mocked(pickPdfs).mockReset().mockResolvedValue([]);
  vi.mocked(openDocument).mockReset().mockImplementation(async (p) => doc(p));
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

async function openEdit(path = "C:/a.pdf") {
  render(<EditScreen />);
  await drop([path]);
}

describe("Editar", () => {
  it("estados: sin PDF lo pide y avisa de lo que no hace", () => {
    render(<EditScreen />);
    expect(button("Aplicar cambios")).toBeDisabled();
    expect(screen.getByText("Añade un PDF.")).toBeInTheDocument();
    expect(screen.getByText(/debajo de las anotaciones y los campos de formulario/)).toBeInTheDocument();
    expect(screen.getByText(/no borra lo que hay debajo/)).toBeInTheDocument();
  });

  it("payload exacto de un rectángulo dibujado con el ratón", async () => {
    await openEdit();
    expect(button("Aplicar cambios")).toBeDisabled();
    await click("Rectángulo");
    dragOnPage([100, 100], [200, 260]);
    expect(elements()).toHaveLength(1);
    await click("Aplicar cambios");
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
    expect(button("Aplicar cambios")).toBeDisabled();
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
    await click("Aplicar cambios");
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
    await click("Aplicar cambios");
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
    expect(button("Aplicar cambios")).toBeDisabled();
    expect(screen.getByText("Escribe algo en cada texto o bórralo.")).toBeInTheDocument();
    type("Texto del elemento", "a".repeat(5001));
    expect(screen.getByText("Cada texto admite hasta 5000 caracteres.")).toBeInTheDocument();
    type("Texto del elemento", "bien");
    expect(button("Aplicar cambios")).toBeEnabled();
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
    await click("Aplicar cambios");
    expect(lastSpec().inputs).toEqual(["C:/a.pdf", "C:/sello.png"]);
  });

  it("un texto largo pegado al borde derecho no salta al moverlo en vertical", async () => {
    await openEdit();
    await click("Texto");
    dragOnPage([560, 40], [560, 40]);
    type("Texto del elemento", "a".repeat(2600));
    const [text] = elements();
    key(text, "ArrowDown", { shiftKey: true });
    fireEvent.pointerDown(text, at(570, 55));
    fireEvent.pointerMove(surface(), at(570, 75));
    fireEvent.pointerUp(surface(), at(570, 75));
    type("Posición Y", "100");
    await click("Aplicar cambios");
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
    await click("Página siguiente");
    expect(elements()).toHaveLength(0);
    await click("Rectángulo");
    dragOnPage([10, 10], [50, 50]);
    await click("Aplicar cambios");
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
    await click("Aplicar cambios");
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
    expect(button("Aplicar cambios")).toBeDisabled();
    expect(submitJob).not.toHaveBeenCalled();
  });

  it("«Elegir PDF» solo pregunta si de verdad se elige otro", async () => {
    await withOne();
    await click("Elegir PDF");
    expect(dialog()).toBeNull();
    vi.mocked(pickPdfs).mockResolvedValue(["c:/A.pdf"]);
    await click("Elegir PDF");
    expect(dialog()).toBeNull();
    vi.mocked(pickPdfs).mockResolvedValue(["C:/b.pdf"]);
    await click("Elegir PDF");
    expect(dialog()).not.toBeNull();
    expect(useOrganize.getState().lists.edit[0].path).toBe("C:/a.pdf");
    await click("Seguir editando");
    expect(elements()).toHaveLength(1);
    await click("Elegir PDF");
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
    await click("Rectángulo");
    dragOnPage([10, 10], [50, 50]);
    act(() => useNav.getState().go("sign"));
    expect(screen.getByRole("button", { name: "Aplicar cambios" })).toBeInTheDocument();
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
    expect(button("Aplicar cambios")).toBeDisabled();
    expect(useEditor.getState().items).toEqual([]);
    expect(useEditor.getState().stamp).toBeNull();
  });

  it("quitar el PDF también pregunta; volver a soltar el mismo, no", async () => {
    await withOne();
    await drop(["C:/a.pdf"]);
    expect(dialog()).toBeNull();
    await click("Quitar");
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
    await click("Aplicar cambios");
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
    await click("Aplicar cambios");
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
    await click("Añadir al centro de la página");
    await click("Firmar PDF");
    expect(saveSignatureImage).not.toHaveBeenCalled();
    expect(lastSpec().inputs).toEqual(["C:/a.pdf", "C:/firma.png"]);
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
