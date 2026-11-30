import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";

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

import { SpError, closeDocument, openDocument, openPath, submitJob } from "../../ipc/client";
import { pickPdfs } from "../../ipc/native";
import type { DocInfo } from "../../ipc/types";
import { useCapabilities } from "../capabilities/store";
import { handleDrop } from "../home/drop";
import { useNav } from "../home/nav";
import { useJobs } from "../jobs/store";
import { useViewer } from "../viewer/store";
import { MergeScreen } from "./MergeScreen";
import { PagesScreen } from "./PagesScreen";
import { SplitScreen } from "./SplitScreen";
import { useOrganize } from "./store";
import { FakeIntersectionObserver } from "./testing";

/** Páginas de cada PDF simulado, según su nombre (5 si no está). */
const PAGES: Record<string, number> = { "uno.pdf": 1, "grande.pdf": 500 };
let nextDoc = 0;
const doc = (path: string): DocInfo => {
  const name = path.split("/").pop() ?? path;
  const count = PAGES[name] ?? 5;
  return { doc_id: `doc-${++nextDoc}`, name, page_count: count, pages: Array.from({ length: count }, () => [595, 842]) };
};

const caps = (availability: "ready" | "missing") => ({
  sources: [],
  targets: [],
  pairs: [],
  engines: [{ id: "qpdf", availability, detail: null }],
});

beforeEach(() => {
  nextJob = 0;
  nextDoc = 0;
  FakeIntersectionObserver.instances = [];
  vi.stubGlobal("IntersectionObserver", FakeIntersectionObserver);
  vi.mocked(submitJob).mockClear();
  vi.mocked(openPath).mockClear();
  vi.mocked(closeDocument).mockClear();
  vi.mocked(openDocument).mockReset().mockImplementation(async (p) => doc(p));
  useOrganize.getState().reset();
  useJobs.getState().reset();
  useViewer.getState().reset();
  useCapabilities.setState({ caps: caps("ready") });
  useNav.setState({ screen: "merge", notice: null, jobsOpen: false });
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
const rows = () =>
  within(screen.getByRole("list", { name: "Documentos, en el orden de la unión" })).getAllByRole("listitem");
const order = () => rows().map((li) => li.getAttribute("data-name"));

/** La tarea `id` termina bien y la pantalla lo dice. */
function finish(id: string) {
  act(() =>
    handler?.({ kind: "done", id, outcome: { outputs: ["C:/salida.pdf"], engine: "qpdf", engines: ["qpdf"] } }),
  );
  expect(screen.getByText(/Listo/)).toBeInTheDocument();
}

describe("Unir", () => {
  it("sin archivos o con uno solo, el botón está deshabilitado y lo explica", async () => {
    render(<MergeScreen />);
    expect(button("Unir PDF")).toBeDisabled();
    expect(button("Unir PDF")).toHaveAccessibleDescription("Añade al menos dos PDF.");
    await drop(["C:/a.pdf"]);
    expect(button("Unir PDF")).toBeDisabled();
  });

  it("soltar PDF en la pantalla los añade sin abrir el visor", async () => {
    render(<MergeScreen />);
    await drop(["C:/a.pdf", "C:/b.pdf"]);
    expect(order()).toEqual(["a.pdf", "b.pdf"]);
    expect(useNav.getState().screen).toBe("merge");
    expect(useViewer.getState().tabs).toHaveLength(0);
    expect(screen.getAllByText("5 páginas")).toHaveLength(2);
  });

  it("envía el orden elegido con subir y bajar", async () => {
    vi.mocked(pickPdfs).mockResolvedValueOnce(["C:/a.pdf", "C:/b.pdf", "C:/c.pdf"]);
    render(<MergeScreen />);
    await click("Añadir PDF");
    await click("Subir c.pdf");
    await click("Bajar a.pdf");
    expect(order()).toEqual(["c.pdf", "a.pdf", "b.pdf"]);
    await click("Bajar a.pdf");
    expect(order()).toEqual(["c.pdf", "b.pdf", "a.pdf"]);
    expect(button("Subir c.pdf")).toBeDisabled();
    await click("Unir PDF");
    expect(submitJob).toHaveBeenCalledWith({
      tool: "organize",
      inputs: ["C:/c.pdf", "C:/b.pdf", "C:/a.pdf"],
      options: { op: "merge" },
      output: "next_to_input",
    });
    expect(useNav.getState().jobsOpen).toBe(true);
  });

  it("reordena arrastrando con el puntero", async () => {
    render(<MergeScreen />);
    await drop(["C:/a.pdf", "C:/b.pdf", "C:/c.pdf"]);
    fireEvent.pointerDown(screen.getAllByTitle("Arrastrar para reordenar")[2], { button: 0, pointerId: 1 });
    fireEvent.pointerEnter(rows()[0]);
    fireEvent.pointerUp(window);
    expect(order()).toEqual(["c.pdf", "a.pdf", "b.pdf"]);
    fireEvent.pointerEnter(rows()[2]);
    expect(order()).toEqual(["c.pdf", "a.pdf", "b.pdf"]);
  });

  it("PDF protegido: pide la contraseña al añadirlo y la envía en su posición", async () => {
    vi.mocked(openDocument).mockImplementation(async (p, pw) => {
      if (p === "C:/s.pdf" && pw !== "buena") {
        throw new SpError({ code: "password", message: "El PDF está protegido.", detail: null });
      }
      return doc(p);
    });
    render(<MergeScreen />);
    await drop(["C:/a.pdf", "C:/s.pdf"]);
    expect(button("Unir PDF")).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Introduce la contraseña"), { target: { value: "buena" } });
    await click("Abrir");
    expect(screen.queryByLabelText("Introduce la contraseña")).toBeNull();
    await click("Unir PDF");
    expect(vi.mocked(submitJob).mock.calls[0][0].options).toEqual({ op: "merge", passwords: [null, "buena"] });
    expect(JSON.stringify(useJobs.getState().jobs)).not.toContain("buena");
  });

  it("Cancelar la contraseña quita el archivo", async () => {
    vi.mocked(openDocument).mockRejectedValueOnce(new SpError({ code: "password", message: "Protegido.", detail: null }));
    render(<MergeScreen />);
    await drop(["C:/s.pdf"]);
    await click("Cancelar");
    expect(useOrganize.getState().lists.merge).toEqual([]);
  });

  it("un error de la tarea se muestra con el detalle del motor", async () => {
    render(<MergeScreen />);
    await drop(["C:/a.pdf", "C:/b.pdf"]);
    await click("Unir PDF");
    act(() =>
      handler?.({
        kind: "failed",
        id: "job-1",
        error: {
          code: "too_large",
          message: "El archivo es demasiado grande.",
          detail: "La operación supera el máximo de 5000 páginas o archivos de salida.",
          user_detail: true,
        },
      }),
    );
    expect(screen.getByRole("alert")).toHaveTextContent("máximo de 5000 páginas");
  });

  it("éxito: muestra progreso y avisos, y abre el PDF en el visor", async () => {
    render(<MergeScreen />);
    await drop(["C:/a.pdf", "C:/b.pdf"]);
    await click("Unir PDF");
    act(() => handler?.({ kind: "progress", id: "job-1", fraction: 0.5, stage: "Uniendo" }));
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "50");
    expect(button("Unir PDF")).toBeDisabled();
    act(() =>
      handler?.({
        kind: "done",
        id: "job-1",
        outcome: { outputs: ["C:/a-unido.pdf"], engine: "qpdf", engines: ["qpdf"], notices: ["Se pierden los marcadores."] },
      }),
    );
    expect(screen.getByText("Se pierden los marcadores.")).toBeInTheDocument();
    await click("Abrir");
    expect(useNav.getState().screen).toBe("viewer");
    expect(openPath).not.toHaveBeenCalled();
  });

  it("el «Listo» desaparece en cuanto cambia la lista, y no vuelve al deshacer el cambio", async () => {
    render(<MergeScreen />);
    await drop(["C:/a.pdf", "C:/b.pdf"]);
    await click("Unir PDF");
    const done = (id: string) =>
      act(() =>
        handler?.({ kind: "done", id, outcome: { outputs: ["C:/a-unido.pdf"], engine: "qpdf", engines: ["qpdf"] } }),
      );
    done("job-1");
    expect(screen.getByText(/Listo/)).toBeInTheDocument();
    await click("Bajar a.pdf");
    expect(screen.queryByText(/Listo/)).toBeNull();
    await click("Subir a.pdf");
    expect(screen.queryByText(/Listo/)).toBeNull();
    // Si la lista cambia con la tarea en marcha, se sigue viendo hasta que acaba.
    await click("Unir PDF");
    await drop(["C:/c.pdf"]);
    expect(screen.getByRole("progressbar")).toBeInTheDocument();
    expect(button("Unir PDF")).toBeDisabled();
    done("job-2");
    expect(screen.queryByText(/Listo/)).toBeNull();
  });

  it("sin qpdf: avisa y no deja lanzar", async () => {
    useCapabilities.setState({ caps: caps("missing") });
    render(<MergeScreen />);
    await drop(["C:/a.pdf", "C:/b.pdf"]);
    expect(button("Unir PDF")).toBeDisabled();
    expect(button("Unir PDF")).toHaveAccessibleDescription("Organizar PDF no está disponible en este equipo.");
  });
});

describe("Dividir", () => {
  beforeEach(() => useNav.setState({ screen: "split" }));
  const field = (n: number) => screen.getByRole("textbox", { name: `Páginas del archivo ${n}` });

  it("sin archivo está deshabilitado", () => {
    render(<SplitScreen />);
    expect(button("Dividir PDF")).toBeDisabled();
  });

  it("rango inválido: mensaje asociado al campo y botón deshabilitado", async () => {
    render(<SplitScreen />);
    await drop(["C:/a.pdf"]);
    expect(button("Dividir PDF")).toBeDisabled();
    fireEvent.change(field(1), { target: { value: "9" } });
    expect(field(1)).toHaveAttribute("aria-invalid", "true");
    expect(field(1)).toHaveAccessibleDescription("«9» no es una página o rango válido; este documento tiene 5 páginas.");
    expect(button("Dividir PDF")).toBeDisabled();
  });

  it("envía un rango por archivo", async () => {
    render(<SplitScreen />);
    await drop(["C:/a.pdf"]);
    fireEvent.change(field(1), { target: { value: " 1-2 " } });
    await click("Añadir otro archivo");
    expect(button("Dividir PDF")).toBeDisabled();
    fireEvent.change(field(2), { target: { value: "3-" } });
    await click("Dividir PDF");
    expect(submitJob).toHaveBeenCalledWith({
      tool: "organize",
      inputs: ["C:/a.pdf"],
      options: { op: "split", mode: { ranges: ["1-2", "3-"] } },
      output: "next_to_input",
    });
  });

  it("un solo rango con todo el documento no hace nada", async () => {
    render(<SplitScreen />);
    await drop(["C:/a.pdf"]);
    fireEvent.change(field(1), { target: { value: "1-5" } });
    expect(button("Dividir PDF")).toBeDisabled();
    expect(button("Dividir PDF")).toHaveAccessibleDescription(/daría el mismo documento/);
  });

  it("«Una por archivo» envía mode each; con una sola página está deshabilitado", async () => {
    render(<SplitScreen />);
    await drop(["C:/a.pdf"]);
    fireEvent.click(screen.getByRole("radio", { name: "Una por archivo" }));
    await click("Dividir PDF");
    expect(vi.mocked(submitJob).mock.calls[0][0].options).toEqual({ op: "split", mode: "each" });
    await drop(["C:/uno.pdf"]);
    expect(button("Dividir PDF")).toBeDisabled();
  });

  it("el «Listo» desaparece al cambiar el texto o el modo", async () => {
    render(<SplitScreen />);
    await drop(["C:/a.pdf"]);
    fireEvent.change(field(1), { target: { value: "1-2" } });
    await click("Dividir PDF");
    finish("job-1");
    fireEvent.change(field(1), { target: { value: "1-3" } });
    expect(screen.queryByText(/Listo/)).toBeNull();
    await click("Dividir PDF");
    finish("job-2");
    fireEvent.click(screen.getByRole("radio", { name: "Una por archivo" }));
    expect(screen.queryByText(/Listo/)).toBeNull();
  });

  it("soltar varios usa el primero, avisa y no abre el visor", async () => {
    render(<SplitScreen />);
    await drop(["C:/a.pdf", "C:/b.pdf"]);
    expect(useOrganize.getState().lists.split.map((i) => i.path)).toEqual(["C:/a.pdf"]);
    expect(useNav.getState().notice).toMatch(/primero/);
    expect(useViewer.getState().tabs).toHaveLength(0);
  });
});

describe("Extraer y Borrar", () => {
  const box = (name: string) => screen.getByRole("textbox", { name });
  const page = (n: number) => screen.getByRole("button", { name: new RegExp(`^Página ${n}(,|$)`) });

  it("extraer: el texto y las miniaturas se reflejan mutuamente", async () => {
    useNav.setState({ screen: "extract-pages" });
    render(<PagesScreen mode="extract" />);
    expect(button("Extraer páginas")).toBeDisabled();
    await drop(["C:/a.pdf"]);
    fireEvent.change(box("Páginas que quieres extraer"), { target: { value: "2-3" } });
    expect(page(2)).toHaveAttribute("aria-pressed", "true");
    expect(page(1)).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(page(5));
    expect(box("Páginas que quieres extraer")).toHaveValue("2-3, 5");
    fireEvent.click(page(2));
    expect(box("Páginas que quieres extraer")).toHaveValue("3, 5");
    await click("Extraer páginas");
    expect(submitJob).toHaveBeenCalledWith({
      tool: "organize",
      inputs: ["C:/a.pdf"],
      options: { op: "extract", pages: "3, 5" },
      output: "next_to_input",
    });
  });

  it("con texto inválido, el mensaje va al campo y las miniaturas no lo pisan", async () => {
    useNav.setState({ screen: "extract-pages" });
    render(<PagesScreen mode="extract" />);
    await drop(["C:/a.pdf"]);
    fireEvent.change(box("Páginas que quieres extraer"), { target: { value: "1, x" } });
    expect(box("Páginas que quieres extraer")).toHaveAccessibleDescription(/«x» no es una página/);
    fireEvent.click(page(2));
    expect(box("Páginas que quieres extraer")).toHaveValue("1, x");
    expect(button("Extraer páginas")).toBeDisabled();
  });

  it("borrar: envía delete y no deja borrar todas", async () => {
    useNav.setState({ screen: "delete-pages" });
    render(<PagesScreen mode="delete" />);
    await drop(["C:/a.pdf"]);
    fireEvent.change(box("Páginas que quieres borrar"), { target: { value: "1-5" } });
    expect(box("Páginas que quieres borrar")).toHaveAccessibleDescription("No puedes borrar todas las páginas.");
    expect(button("Borrar páginas")).toBeDisabled();
    fireEvent.change(box("Páginas que quieres borrar"), { target: { value: "" } });
    fireEvent.click(page(4));
    expect(page(4)).toHaveAccessibleName("Página 4, se borrará");
    await click("Borrar páginas");
    expect(vi.mocked(submitJob).mock.calls[0][0].options).toEqual({ op: "delete", pages: "4" });
  });

  it.each([
    ["extract", "extract-pages", "Páginas que quieres extraer", "Extraer páginas"],
    ["delete", "delete-pages", "Páginas que quieres borrar", "Borrar páginas"],
  ] as const)("%s: el «Listo» desaparece al cambiar las páginas", async (mode, screenId, label, run) => {
    useNav.setState({ screen: screenId });
    render(<PagesScreen mode={mode} />);
    await drop(["C:/a.pdf"]);
    fireEvent.change(box(label), { target: { value: "2" } });
    await click(run);
    finish("job-1");
    fireEvent.click(page(3));
    expect(screen.queryByText(/Listo/)).toBeNull();
  });

  it("500 páginas: solo se montan las imágenes visibles", async () => {
    useNav.setState({ screen: "delete-pages" });
    const { container } = render(<PagesScreen mode="delete" />);
    await drop(["C:/grande.pdf"]);
    expect(container.querySelectorAll("img")).toHaveLength(0);
    act(() => FakeIntersectionObserver.emit((i) => i < 12));
    expect(container.querySelectorAll("img")).toHaveLength(12);
    expect(container.querySelector("img")?.getAttribute("src")).toContain("/page/doc-1/0?w=");
    act(() => FakeIntersectionObserver.emit((i) => i >= 100 && i < 112));
    expect(container.querySelectorAll("img")).toHaveLength(12);
    expect(container.querySelector("img")?.getAttribute("src")).toContain("/page/doc-1/100?w=");
  });

  it("las miniaturas se recorren con las flechas y son una sola parada de tabulador", async () => {
    useNav.setState({ screen: "extract-pages" });
    render(<PagesScreen mode="extract" />);
    await drop(["C:/a.pdf"]);
    expect(page(1)).toHaveAttribute("tabindex", "0");
    expect(page(2)).toHaveAttribute("tabindex", "-1");
    act(() => page(1).focus());
    fireEvent.keyDown(page(1), { key: "ArrowRight" });
    expect(page(2)).toHaveFocus();
    fireEvent.keyDown(page(2), { key: "End" });
    expect(page(5)).toHaveFocus();
    expect(page(5)).toHaveAttribute("tabindex", "0");
  });

  it("cierra el documento al salir de la pantalla y lo reabre al volver", async () => {
    useNav.setState({ screen: "extract-pages" });
    const first = render(<PagesScreen mode="extract" />);
    await drop(["C:/a.pdf"]);
    expect(closeDocument).not.toHaveBeenCalled();
    first.unmount();
    expect(closeDocument).toHaveBeenCalledWith("doc-1");
    render(<PagesScreen mode="extract" />);
    await flush();
    expect(openDocument).toHaveBeenCalledTimes(2);
  });
});
