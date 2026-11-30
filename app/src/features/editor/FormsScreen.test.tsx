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
  listFormFields: vi.fn(),
}));

import { SpError, listFormFields, openDocument, submitJob } from "../../ipc/client";
import type { DocInfo, FormField } from "../../ipc/types";
import { useCapabilities } from "../capabilities/store";
import { handleDrop } from "../home/drop";
import { useNav } from "../home/nav";
import { useJobs } from "../jobs/store";
import { useOrganize } from "../organize/store";
import { useViewer } from "../viewer/store";
import { buildFormOperation, changedValues, fieldProblem } from "./forms";
import { FormsScreen } from "./FormsScreen";
import { useEditor } from "./store";

const text = (id: string, value: string[], extra: Partial<FormField> = {}, multiline = false, max: number | null = null): FormField => ({
  id,
  label: id,
  page: 1,
  kind: { type: "text", multiline, max_len: max },
  value,
  read_only: false,
  ...extra,
});

const choice = (id: string, value: string[], editable: boolean, multi: boolean, page = 2): FormField => ({
  id,
  label: id,
  page,
  kind: { type: "choice", options: ["es", "co"], labels: ["España", "Colombia"], editable, multi },
  value,
  read_only: false,
});

const FIELDS: FormField[] = [
  text("Nombre", ["José"]),
  text("Notas", [], {}, true),
  text("Código", [], {}, false, 3),
  text("Fijo", ["intocable"], { read_only: true }),
  { id: "Acepto", label: "Acepto", page: 1, kind: { type: "checkbox" }, value: ["on"], read_only: false },
  { id: "Color", label: "Color", page: 1, kind: { type: "radio", options: ["rojo", "azul"] }, value: ["rojo"], read_only: false },
  choice("País", ["es"], false, false),
  choice("Otro", ["co"], true, false),
  choice("Varios", [], false, true),
];

const doc = (path: string): DocInfo => ({ doc_id: `doc-${path}`, name: path, page_count: 2, pages: [[600, 800], [600, 800]] });

beforeEach(() => {
  nextJob = 0;
  vi.mocked(submitJob).mockClear();
  vi.mocked(openDocument).mockReset().mockImplementation(async (p) => doc(p));
  vi.mocked(listFormFields).mockReset().mockResolvedValue(FIELDS);
  useOrganize.getState().reset();
  useEditor.getState().reset();
  useViewer.getState().reset();
  useJobs.getState().reset();
  useCapabilities.setState({ caps: { sources: [], targets: [], pairs: [], engines: [{ id: "qpdf", availability: "ready", detail: null }] } });
  useNav.setState({ screen: "forms", notice: null, jobsOpen: false, leaveGuard: null });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const flush = () => act(() => new Promise<void>((r) => setTimeout(r, 0)));
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const box = (name: string | RegExp) => screen.getByRole("textbox", { name });
const type = (el: HTMLElement, value: string) => fireEvent.change(el, { target: { value } });
const lastSpec = () => vi.mocked(submitJob).mock.calls[vi.mocked(submitJob).mock.calls.length - 1][0];
async function click(el: HTMLElement) {
  await act(async () => {
    fireEvent.click(el);
  });
  await flush();
}
async function open(path = "C:/a.pdf") {
  render(<FormsScreen />);
  act(() => handleDrop([path]));
  await flush();
  await flush();
}

describe("valores de formulario", () => {
  it("solo envía lo que queda distinto, y nunca lo de solo lectura", () => {
    const edits = {
      Nombre: ["José"],
      Notas: [""],
      Fijo: ["otro"],
      Acepto: [],
      Varios: ["co", "es"],
    };

    expect(changedValues(FIELDS, edits)).toEqual({ Acepto: [], Varios: ["co", "es"] });
    expect(changedValues(FIELDS, { Notas: ["a"] })).toEqual({ Notas: ["a"] });
    expect(buildFormOperation(FIELDS, { Nombre: [] }, true)).toEqual({ op: "fill_form", values: { Nombre: [] }, flatten: true });
    expect(Object.keys(changedValues([text("__proto__", [])], JSON.parse('{"__proto__":["x"]}')))).toEqual(["__proto__"]);
  });

  it("cuenta los caracteres como Rust", () => {
    const code = FIELDS[2];

    expect(fieldProblem(code, ["ñ😀a"])).toBeUndefined();
    expect(fieldProblem(code, ["abcd"])).toMatch(/Como mucho 3/);
  });
});

describe("Rellenar formularios", () => {
  it("vacío: pide un PDF", () => {
    render(<FormsScreen />);

    expect(screen.getByText("Añade un PDF para ver sus campos.")).toBeInTheDocument();
    expect(button("Rellenar formulario")).toBeDisabled();
    expect(listFormFields).not.toHaveBeenCalled();
  });

  it("enseña lo que ya tenía cada campo, por página", async () => {
    await open();

    expect(screen.getByRole("heading", { name: "Campos de la página 1" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Campos de la página 2" })).toBeInTheDocument();
    expect(box("Nombre")).toHaveValue("José");
    expect(box("Fijo (solo lectura)")).toHaveValue("intocable");
    expect(box("Fijo (solo lectura)")).toHaveAttribute("readonly");
    expect(screen.getByRole("checkbox", { name: "Acepto" })).toBeChecked();
    expect(screen.getByRole("radio", { name: "rojo" })).toBeChecked();
    expect(screen.getByRole("combobox", { name: "País" })).toHaveDisplayValue("España");
    expect(screen.getByRole("combobox", { name: "Otro" })).toHaveValue("Colombia");
    expect(screen.getByRole("group", { name: "Varios" })).toBeInTheDocument();
    expect(screen.getByText("Cambia algún campo.")).toBeInTheDocument();
  });

  it("envía los cambios de cada control, con la contraseña del PDF", async () => {
    vi.mocked(openDocument).mockImplementation(async (p, password) => {
      if (!password) throw new SpError({ code: "password", message: "Contraseña", detail: null });
      return doc(p);
    });
    await open();
    await act(() => useOrganize.getState().submitPassword("forms", useOrganize.getState().lists.forms[0].id, "abre"));
    await flush();
    expect(listFormFields).toHaveBeenCalledWith("C:/a.pdf", "abre");

    type(box("Nombre"), "");
    type(box("Notas"), "una\ndos");
    await click(screen.getByRole("checkbox", { name: "Acepto" }));
    await click(screen.getByRole("radio", { name: "azul" }));
    type(screen.getByRole("combobox", { name: "País" }), "1");
    type(screen.getByRole("combobox", { name: "Otro" }), "Perú");
    await click(screen.getByRole("checkbox", { name: "España" }));
    await click(button("Rellenar formulario"));

    expect(lastSpec()).toMatchObject({
      tool: "docops",
      inputs: ["C:/a.pdf"],
      options: {
        op: "fill_form",
        flatten: false,
        password: "abre",
        values: { Nombre: [], Notas: ["una\ndos"], Acepto: [], Color: ["azul"], País: ["co"], Otro: ["Perú"], Varios: ["es"] },
      },
    });
  });

  it("en una lista editable no reescribe lo que se teclea aunque coincida con un valor guardado", async () => {
    await open();
    const other = screen.getByRole("combobox", { name: "Otro" });

    type(other, "es");
    expect(other).toHaveValue("es");
    expect(screen.getByText("Se guardará como la opción «España».")).toBeInTheDocument();
    type(other, "esto");
    expect(other).toHaveValue("esto");
    expect(screen.queryByText(/Se guardará como/)).toBeNull();
    await click(button("Rellenar formulario"));
    expect(lastSpec()).toMatchObject({ options: { values: { Otro: ["esto"] } } });

    // Elegir una opción de verdad (por su nombre) envía su valor.
    act(() => useJobs.getState().apply({ kind: "done", id: "job-1", outcome: { outputs: ["C:/a-rellenado.pdf"], engine: "qpdf", engines: ["qpdf"], notices: [] } }));
    type(other, "España");
    expect(other).toHaveValue("España");
    await click(button("Rellenar formulario"));
    expect(lastSpec()).toMatchObject({ options: { values: { Otro: ["es"] } } });
  });

  it("aplanar sin cambios se puede; un texto demasiado largo, no", async () => {
    await open();

    await click(screen.getByRole("switch", { name: "Aplanar al guardar" }));
    expect(button("Rellenar formulario")).toBeEnabled();
    type(box("Código"), "abcd");
    expect(button("Rellenar formulario")).toBeDisabled();
    expect(screen.getByRole("alert")).toHaveTextContent("Como mucho 3");
    expect(screen.getByText("Revisa el campo «Código».")).toBeInTheDocument();
  });

  it("con cambios sin aplicar, salir, quitar u otro PDF preguntan antes", async () => {
    await open();
    type(box("Nombre"), "Ana");

    act(() => useNav.getState().go("home"));
    expect(screen.getByRole("alertdialog")).toHaveTextContent("escrito en el formulario");
    expect(useNav.getState().screen).toBe("forms");
    await click(button("Seguir editando"));
    expect(box("Nombre")).toHaveValue("Ana");

    act(() => handleDrop(["C:/b.pdf"]));
    expect(screen.getByRole("alertdialog")).toBeInTheDocument();
    await click(button("Seguir editando"));
    await click(button("Quitar"));
    await click(button("Descartar cambios"));
    expect(screen.getByText("Añade un PDF para ver sus campos.")).toBeInTheDocument();
  });

  it("deshacer el cambio a mano o aplicarlo deja de preguntar", async () => {
    await open();
    type(box("Nombre"), "Ana");
    type(box("Nombre"), "José");
    act(() => useNav.getState().go("home"));
    expect(screen.queryByRole("alertdialog")).toBeNull();

    useNav.setState({ screen: "forms" });
    type(box("Nombre"), "Ana");
    await click(button("Rellenar formulario"));
    act(() => useJobs.getState().apply({ kind: "done", id: "job-1", outcome: { outputs: ["C:/a-rellenado.pdf"], engine: "qpdf", engines: ["qpdf"], notices: [] } }));
    await flush();
    act(() => useNav.getState().go("home"));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(useNav.getState().screen).toBe("home");
  });

  it("sin campos y con error lo dice", async () => {
    vi.mocked(listFormFields).mockResolvedValueOnce([]);
    await open();
    expect(screen.getByText("Este PDF no tiene campos que se puedan rellenar.")).toBeInTheDocument();
    expect(button("Rellenar formulario")).toBeDisabled();

    cleanup();
    useOrganize.getState().reset();
    vi.mocked(listFormFields).mockRejectedValueOnce(
      new SpError({ code: "unsupported", message: "No admitido", detail: "Es un formulario XFA dinámico.", user_detail: true }),
    );
    await open("C:/x.pdf");
    expect(screen.getByRole("alert")).toHaveTextContent("XFA dinámico");
    expect(button("Rellenar formulario")).toBeDisabled();
  });
});
