import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode } from "react";

let handler: ((e: unknown) => void) | undefined;
let nextJob = 0;
vi.mock("../../ipc/native", () => ({
  pickPdfs: vi.fn(async () => []),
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
}));

import { SpError, openDocument, submitJob } from "../../ipc/client";
import type { DocInfo, ItemSpec, JobSpec, PageSize } from "../../ipc/types";
import { useCapabilities } from "../capabilities/store";
import { handleDrop } from "../home/drop";
import { useNav } from "../home/nav";
import { useJobs } from "../jobs/store";
import { useViewer } from "../viewer/store";
import { useArrangements } from "./arrangement";
import { OrganizeScreen } from "./OrganizeScreen";
import { TOO_MANY } from "./pages";
import { RotateScreen } from "./RotateScreen";
import { useOrganize } from "./store";
import { FakeIntersectionObserver } from "./testing";

/** Páginas de cada PDF simulado, según su nombre (3 si no está). */
const PAGES: Record<string, number> = { "dos.pdf": 2, "grande.pdf": 500, "enorme.pdf": 5001 };
const PORTRAIT: PageSize = [595, 842];
let nextDoc = 0;
/** Qué archivo hay detrás de cada documento abierto. */
const opened = new Map<string, string>();
const doc = (path: string): DocInfo => {
  const name = path.split("/").pop() ?? path;
  const count = PAGES[name] ?? 3;
  const doc_id = `doc-${++nextDoc}`;
  opened.set(doc_id, path);
  return { doc_id, name, page_count: count, pages: Array.from({ length: count }, () => PORTRAIT) };
};

beforeEach(() => {
  nextJob = 0;
  nextDoc = 0;
  opened.clear();
  FakeIntersectionObserver.instances = [];
  vi.stubGlobal("IntersectionObserver", FakeIntersectionObserver);
  vi.mocked(submitJob).mockClear();
  vi.mocked(openDocument).mockReset().mockImplementation(async (p) => doc(p));
  useOrganize.getState().reset();
  useArrangements.getState().reset();
  useJobs.getState().reset();
  useViewer.getState().reset();
  useCapabilities.setState({
    caps: { sources: [], targets: [], pairs: [], engines: [{ id: "qpdf", availability: "ready", detail: null }] },
  });
  useNav.setState({ screen: "organize", notice: null, jobsOpen: false });
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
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
const seeAll = () => act(() => FakeIntersectionObserver.emit(() => true));
const cells = () => Array.from(document.querySelectorAll<HTMLButtonElement>("button[data-cell]"));
const names = () => cells().map((c) => c.getAttribute("aria-label"));
const cell = (position: number) => cells()[position - 1];
const key = (position: number, k: string, mods: { altKey?: boolean; shiftKey?: boolean; ctrlKey?: boolean } = {}) =>
  fireEvent.keyDown(cell(position), { key: k, ...mods });
const select = (...positions: number[]) => positions.forEach((p) => fireEvent.click(cell(p)));

/** Lo que se ve en cada hueco, leído de la pantalla: archivo, página y giro, o blanco y sus lados. */
function onScreen(): string[] {
  seeAll();
  return cells().map((c) => {
    const img = c.querySelector("img");
    if (!img) {
      const frame = c.querySelector<HTMLElement>("[data-frame]")!;
      const w = parseFloat(frame.style.width);
      const h = parseFloat(frame.style.height);
      return `blanco ${w < h ? "vertical" : "apaisado"}`;
    }
    const [, id, index] = /\/page\/([^/]+)\/(\d+)/.exec(img.getAttribute("src")!)!;
    const turn = /rotate\((\d+)deg\)/.exec(img.style.transform)![1];
    return `${opened.get(id)} p${Number(index) + 1} ${turn}`;
  });
}

/** Lo mismo, leído de lo que se envió. */
function submitted(): string[] {
  const calls = vi.mocked(submitJob).mock.calls;
  const spec: JobSpec = calls[calls.length - 1][0];
  const items = (spec.options as { items: ItemSpec[] }).items;
  return items.map((it) =>
    "blank" in it
      ? `blanco ${it.blank[0] < it.blank[1] ? "vertical" : "apaisado"}`
      : `${spec.inputs[it.source]} p${it.page} ${it.rotate ?? 0}`,
  );
}

describe("Organizar", () => {
  it("lo que se ve es lo que se envía: mover, girar, blanco, quitar y varios archivos", async () => {
    render(<OrganizeScreen />);
    await drop(["C:/a.pdf", "C:/b.pdf"]);
    expect(cells()).toHaveLength(6);
    act(() => cell(4).focus());
    key(4, "ArrowLeft", { altKey: true });
    key(3, "ArrowLeft", { altKey: true });
    key(2, "r");
    select(2);
    await click("Página en blanco");
    select(2);
    select(6);
    await click("Quitar páginas");
    const seen = onScreen();
    expect(seen).toEqual([
      "C:/a.pdf p1 0",
      "C:/b.pdf p1 90",
      "blanco apaisado",
      "C:/a.pdf p2 0",
      "C:/a.pdf p3 0",
      "C:/b.pdf p3 0",
    ]);
    await click("Organizar PDF");
    expect(submitted()).toEqual(seen);
    expect(vi.mocked(submitJob).mock.calls[0][0]).toMatchObject({
      tool: "organize",
      inputs: ["C:/a.pdf", "C:/b.pdf"],
      options: { op: "organize" },
      output: "next_to_input",
    });
  });

  it("al quitar un archivo añadido, las páginas que quedan siguen apuntando al suyo", async () => {
    render(<OrganizeScreen />);
    await drop(["C:/a.pdf", "C:/b.pdf", "C:/c.pdf"]);
    act(() => cell(7).focus());
    for (let p = 7; p > 1; p--) key(p, "ArrowLeft", { altKey: true });
    await click("Quitar b.pdf");
    const seen = onScreen();
    expect(seen).toEqual([
      "C:/c.pdf p1 0",
      "C:/a.pdf p1 0",
      "C:/a.pdf p2 0",
      "C:/a.pdf p3 0",
      "C:/c.pdf p2 0",
      "C:/c.pdf p3 0",
    ]);
    expect(names()[0]).toBe("Posición 1 de 6: página 1 del PDF 2 (c.pdf)");
    await click("Organizar PDF");
    expect(vi.mocked(submitJob).mock.calls[0][0].inputs).toEqual(["C:/a.pdf", "C:/c.pdf"]);
    expect(submitted()).toEqual(seen);
  });

  it("añadir dos veces el mismo archivo no duplica nada y lo avisa", async () => {
    render(<OrganizeScreen />);
    await drop(["C:/a.pdf"]);
    select(1);
    await click("Girar a la derecha");
    await drop(["c:/A.PDF", "C:/dos.pdf"]);
    expect(useNav.getState().notice).toBe("Ese PDF ya está en la lista.");
    const seen = onScreen();
    expect(seen).toHaveLength(5);
    expect(seen[0]).toBe("C:/a.pdf p1 90");
    await click("Organizar PDF");
    expect(vi.mocked(submitJob).mock.calls[0][0].inputs).toEqual(["C:/a.pdf", "C:/dos.pdf"]);
    expect(submitted()).toEqual(seen);
  });

  it("si se quitan todas las páginas de un archivo, no se envía", async () => {
    render(<OrganizeScreen />);
    await drop(["C:/dos.pdf", "C:/b.pdf"]);
    select(1, 2);
    key(1, "Delete");
    const seen = onScreen();
    await click("Organizar PDF");
    expect(button("Organizar PDF")).toBeDisabled();
    expect(submitJob).not.toHaveBeenCalled();
    // `b.pdf` solo, entero y en orden: sería el mismo documento.
    expect(seen).toEqual(["C:/b.pdf p1 0", "C:/b.pdf p2 0", "C:/b.pdf p3 0"]);
    expect(button("Organizar PDF")).toHaveAccessibleDescription(/daría el mismo documento/);
    select(1);
    await click("Girar a la derecha");
    await click("Organizar PDF");
    expect(vi.mocked(submitJob).mock.calls[0][0].inputs).toEqual(["C:/b.pdf"]);
    // Su lugar en la lista, para que un error lo nombre bien.
    expect(vi.mocked(submitJob).mock.calls[0][0].options).toMatchObject({ positions: [2] });
  });

  it("teclado: seleccionar, mover con Alt+flechas, girar con R y quitar con Supr; el foco acompaña", async () => {
    render(<OrganizeScreen />);
    await drop(["C:/a.pdf"]);
    expect(button("Organizar PDF")).toBeDisabled();
    expect(cell(1)).toHaveAttribute("tabindex", "0");
    expect(cell(2)).toHaveAttribute("tabindex", "-1");
    act(() => cell(1).focus());
    key(1, "ArrowRight");
    expect(cell(2)).toHaveFocus();
    key(2, "ArrowRight", { altKey: true });
    expect(names()[2]).toBe("Posición 3 de 3: página 2 del PDF 1 (a.pdf)");
    expect(cell(3)).toHaveFocus();
    expect(screen.getByText("Movida a la posición 3 de 3.")).toBeInTheDocument();
    key(3, "r");
    expect(names()[2]).toMatch(/girada 90 grados$/);
    key(3, "R", { shiftKey: true });
    key(3, "R", { shiftKey: true });
    expect(names()[2]).toMatch(/girada 270 grados$/);
    key(3, "Delete");
    expect(cells()).toHaveLength(2);
    expect(cell(2)).toHaveFocus();
  });

  it("las teclas actúan sobre la selección si la página enfocada está en ella", async () => {
    render(<OrganizeScreen />);
    await drop(["C:/a.pdf"]);
    select(2, 3);
    expect(cell(2)).toHaveAttribute("aria-pressed", "true");
    act(() => cell(2).focus());
    key(2, "ArrowLeft", { altKey: true });
    expect(onScreen()).toEqual(["C:/a.pdf p2 0", "C:/a.pdf p3 0", "C:/a.pdf p1 0"]);
    key(3, "r");
    expect(onScreen()[2]).toBe("C:/a.pdf p1 90");
    expect(onScreen()[0]).toBe("C:/a.pdf p2 0");
    key(1, "a", { ctrlKey: true });
    expect(cells().every((c) => c.getAttribute("aria-pressed") === "true")).toBe(true);
    await click("Quitar selección");
    expect(button("Quitar páginas")).toBeDisabled();
  });

  it("borrar todo deshabilita guardar; Restablecer lo devuelve", async () => {
    render(<OrganizeScreen />);
    await drop(["C:/a.pdf"]);
    await click("Seleccionar todas");
    await click("Quitar páginas");
    expect(cells()).toHaveLength(0);
    expect(button("Organizar PDF")).toBeDisabled();
    expect(button("Organizar PDF")).toHaveAccessibleDescription("No queda ninguna página.");
    await click("Página en blanco");
    expect(button("Organizar PDF")).toHaveAccessibleDescription("Deja al menos una página de un PDF.");
    await click("Restablecer");
    expect(onScreen()).toEqual(["C:/a.pdf p1 0", "C:/a.pdf p2 0", "C:/a.pdf p3 0"]);
  });

  it("reordena arrastrando con el puntero sin marcar la página arrastrada", async () => {
    render(<OrganizeScreen />);
    await drop(["C:/a.pdf"]);
    const dragged = cell(3);
    fireEvent.pointerDown(dragged, { button: 0, pointerId: 1, clientX: 200, clientY: 10 });
    fireEvent.pointerMove(dragged, { pointerId: 1, clientX: 150, clientY: 10 });
    fireEvent.pointerEnter(cell(1));
    fireEvent.pointerUp(window);
    fireEvent.click(dragged);
    expect(dragged).toHaveAttribute("aria-pressed", "false");
    expect(onScreen()).toEqual(["C:/a.pdf p3 0", "C:/a.pdf p1 0", "C:/a.pdf p2 0"]);
    fireEvent.pointerEnter(cell(3));
    expect(onScreen()[0]).toBe("C:/a.pdf p3 0");
    // Un clic sin arrastre (con un temblor de pocos píxeles) sigue marcando.
    fireEvent.pointerDown(cell(2), { button: 0, pointerId: 1, clientX: 5, clientY: 5 });
    fireEvent.pointerMove(cell(2), { pointerId: 1, clientX: 7, clientY: 5 });
    fireEvent.pointerUp(window);
    fireEvent.click(cell(2));
    expect(cell(2)).toHaveAttribute("aria-pressed", "true");
  });

  it("el orden y los giros se conservan al salir y volver, también con StrictMode", async () => {
    const view = () =>
      render(
        <StrictMode>
          <OrganizeScreen />
        </StrictMode>,
      );
    const first = view();
    await drop(["C:/a.pdf"]);
    act(() => cell(2).focus());
    key(2, "r");
    key(2, "ArrowLeft", { altKey: true });
    first.unmount();
    vi.mocked(openDocument).mockClear();
    view();
    await flush();
    expect(openDocument).toHaveBeenCalledTimes(1);
    expect(onScreen()).toEqual(["C:/a.pdf p2 90", "C:/a.pdf p1 0", "C:/a.pdf p3 0"]);
  });

  it("archivo protegido: bloquea hasta tener la contraseña y la envía en su posición", async () => {
    vi.mocked(openDocument).mockImplementation(async (p, pw) => {
      if (p === "C:/s.pdf" && pw !== "buena") throw new SpError({ code: "password", message: "Protegido.", detail: null });
      return doc(p);
    });
    render(<OrganizeScreen />);
    await drop(["C:/a.pdf", "C:/s.pdf"]);
    expect(button("Organizar PDF")).toHaveAccessibleDescription("Escribe la contraseña o quita el archivo protegido.");
    fireEvent.change(screen.getByLabelText("Introduce la contraseña"), { target: { value: "buena" } });
    await click("Abrir");
    expect(cells()).toHaveLength(6);
    act(() => cell(6).focus());
    key(6, "r");
    await click("Organizar PDF");
    expect(vi.mocked(submitJob).mock.calls[0][0].options).toMatchObject({ passwords: [null, "buena"] });
    expect(JSON.stringify(useArrangements.getState().organize)).not.toContain("buena");
    expect(document.body.innerHTML).not.toContain("buena");
  });

  it("el «Listo» desaparece en cuanto cambian las páginas", async () => {
    render(<OrganizeScreen />);
    await drop(["C:/a.pdf"]);
    select(1);
    await click("Girar a la derecha");
    await click("Organizar PDF");
    act(() =>
      handler?.({
        kind: "done",
        id: "job-1",
        outcome: { outputs: ["C:/a-organizado.pdf"], engine: "qpdf", engines: ["qpdf"] },
      }),
    );
    expect(screen.getByText(/Listo/)).toBeInTheDocument();
    await click("Girar a la derecha");
    expect(screen.queryByText(/Listo/)).toBeNull();
  });

  it("500 páginas: solo se montan las imágenes visibles", async () => {
    render(<OrganizeScreen />);
    await drop(["C:/grande.pdf"]);
    expect(cells()).toHaveLength(500);
    expect(document.querySelectorAll("img")).toHaveLength(0);
    act(() => FakeIntersectionObserver.emit((i) => i < 12));
    expect(document.querySelectorAll("img")).toHaveLength(12);
  });

  it("más de 5000 páginas: no deja enviar y da el mensaje del motor", async () => {
    render(<OrganizeScreen />);
    await drop(["C:/enorme.pdf"]);
    expect(button("Organizar PDF")).toBeDisabled();
    expect(button("Organizar PDF")).toHaveAccessibleDescription(TOO_MANY);
  }, 30_000);
});

describe("Rotar", () => {
  beforeEach(() => useNav.setState({ screen: "rotate" }));

  it("gira con R y con los botones, previsualiza y envía solo lo girado", async () => {
    render(<RotateScreen />);
    expect(button("Rotar PDF")).toBeDisabled();
    await drop(["C:/a.pdf"]);
    expect(button("Rotar PDF")).toHaveAccessibleDescription("Gira al menos una página.");
    act(() => cell(2).focus());
    key(2, "r");
    select(3);
    await click("Girar a la izquierda");
    expect(names()).toEqual(["Página 1", "Página 2, girada 90 grados", "Página 3, girada 270 grados"]);
    expect(onScreen()).toEqual(["C:/a.pdf p1 0", "C:/a.pdf p2 90", "C:/a.pdf p3 270"]);
    // No se puede mover ni quitar.
    key(2, "Delete");
    key(2, "ArrowLeft", { altKey: true });
    expect(cells()).toHaveLength(3);
    expect(screen.queryByRole("button", { name: "Quitar páginas" })).toBeNull();
    await click("Rotar PDF");
    expect(submitJob).toHaveBeenCalledWith({
      tool: "organize",
      inputs: ["C:/a.pdf"],
      options: { op: "rotate", rotations: { "2": 90, "3": 270 } },
      output: "next_to_input",
    });
  });

  it("cuatro giros vuelven a 0 y deshabilitan; sustituir el archivo empieza de cero", async () => {
    render(<RotateScreen />);
    await drop(["C:/a.pdf"]);
    act(() => cell(1).focus());
    for (let i = 0; i < 4; i++) key(1, "r");
    expect(button("Rotar PDF")).toBeDisabled();
    key(1, "r");
    await drop(["C:/dos.pdf"]);
    expect(onScreen()).toEqual(["C:/dos.pdf p1 0", "C:/dos.pdf p2 0"]);
    expect(button("Rotar PDF")).toBeDisabled();
  });

  it("un documento de más de 5000 páginas no se puede girar", async () => {
    render(<RotateScreen />);
    await drop(["C:/enorme.pdf"]);
    expect(button("Rotar PDF")).toHaveAccessibleDescription(TOO_MANY);
  }, 30_000);
});
