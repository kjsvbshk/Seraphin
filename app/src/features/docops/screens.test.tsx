import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";

let handler: ((e: unknown) => void) | undefined;
let nextJob = 0;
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
  listFormFields: vi.fn(async () => []),
  imageThumbnail: vi.fn(async () => "data:image/png;base64,AAAA"),
}));

import { SpError, openDocument, submitJob } from "../../ipc/client";
import { pickFiles } from "../../ipc/native";
import type { DocInfo, SpErrorPayload } from "../../ipc/types";
import { useCapabilities } from "../capabilities/store";
import { handleDrop } from "../home/drop";
import { useNav } from "../home/nav";
import { JobsPanel } from "../jobs/JobsPanel";
import { useJobs } from "../jobs/store";
import { FormsScreen } from "../editor/FormsScreen";
import { SplitScreen } from "../organize/SplitScreen";
import { useOrganize } from "../organize/store";
import { CompressScreen } from "./CompressScreen";
import { FlattenScreen } from "./FlattenScreen";
import { NumbersScreen } from "./NumbersScreen";
import { PDFA_ENCRYPTED, PdfAScreen } from "./PdfAScreen";
import { useWatermarkImage } from "./options";
import { ProtectScreen } from "./ProtectScreen";
import { UnlockScreen } from "./UnlockScreen";
import { WatermarkScreen } from "./WatermarkScreen";

const doc = (path: string): DocInfo => ({
  doc_id: "doc-1",
  name: path.split("/").pop() ?? path,
  page_count: 5,
  pages: Array.from({ length: 5 }, () => [600, 800]),
});

const caps = (availability: "ready" | "missing") => ({
  sources: [],
  targets: [],
  pairs: [],
  engines: [{ id: "qpdf", availability, detail: null }],
});

beforeEach(() => {
  nextJob = 0;
  vi.mocked(submitJob).mockClear();
  vi.mocked(pickFiles).mockReset().mockResolvedValue([]);
  vi.mocked(openDocument).mockReset().mockImplementation(async (p) => doc(p));
  useOrganize.getState().reset();
  useJobs.getState().reset();
  useWatermarkImage.getState().reset();
  useCapabilities.setState({ caps: caps("ready") });
  useNav.setState({ screen: "protect", notice: null, jobsOpen: false });
});
afterEach(cleanup);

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
const valueOf = (label: string | RegExp) => (screen.getByLabelText(label) as HTMLInputElement).value;
const radio = (name: string | RegExp) => fireEvent.click(screen.getByRole("radio", { name }));
const lastSpec = () => vi.mocked(submitJob).mock.calls[vi.mocked(submitJob).mock.calls.length - 1][0];
const done = (id: string, notices: string[] = []) =>
  act(() => handler?.({ kind: "done", id, outcome: { outputs: ["C:/salida.pdf"], engine: "qpdf", engines: ["qpdf"], notices } }));
const fail = (id: string, error: SpErrorPayload) => act(() => handler?.({ kind: "failed", id, error }));

const OWNER = "Para quitar las restricciones hace falta la contraseña de propietario.";
const ownerError: SpErrorPayload = { code: "password", message: "El archivo está protegido con contraseña.", detail: OWNER, user_detail: true };

describe("Proteger", () => {
  async function open() {
    render(<ProtectScreen />);
    await drop(["C:/a.pdf"]);
  }

  it("protect_mismatch_disables_submit", async () => {
    await open();
    expect(button("Proteger PDF")).toBeDisabled();
    type("Contraseña nueva", "secreta1");
    type("Repite la contraseña", "secreta2");
    expect(button("Proteger PDF")).toBeDisabled();
    expect(screen.getByRole("alert")).toHaveTextContent("Las contraseñas no coinciden.");
    type("Repite la contraseña", "secreta1");
    expect(button("Proteger PDF")).toBeEnabled();
  });

  it("no admite más de 127 bytes", async () => {
    await open();
    type("Contraseña nueva", "ñ".repeat(64));
    type("Repite la contraseña", "ñ".repeat(64));
    expect(button("Proteger PDF")).toBeDisabled();
    expect(screen.getByRole("alert")).toHaveTextContent("hasta 127 bytes");
  });

  it("los campos son de contraseña y se pueden mostrar", async () => {
    await open();
    expect(screen.getByLabelText("Contraseña nueva")).toHaveAttribute("type", "password");
    fireEvent.click(screen.getByRole("checkbox", { name: "Mostrar las contraseñas" }));
    expect(screen.getByLabelText("Contraseña nueva")).toHaveAttribute("type", "text");
    expect(screen.getByLabelText("Repite la contraseña")).toHaveAttribute("type", "text");
  });

  it("password_not_kept_in_store", async () => {
    await open();
    type("Contraseña nueva", "secreta1");
    type("Repite la contraseña", "secreta1");
    await click("Proteger PDF");
    expect(lastSpec()).toEqual({ tool: "docops", inputs: ["C:/a.pdf"], options: { op: "protect", new_password: "secreta1" }, output: "next_to_input" });
    expect(valueOf("Contraseña nueva")).toBe("");
    expect(valueOf("Repite la contraseña")).toBe("");
    expect(JSON.stringify(useJobs.getState().jobs)).not.toContain("secreta1");
    expect(useJobs.getState().jobs[0].usedPassword).toBe(true);
    fail("job-1", { code: "io", message: "No se pudo.", detail: null });
    render(<JobsPanel />);
    expect(screen.queryByRole("button", { name: "Reintentar" })).toBeNull();
  });

  it("si el PDF tiene restricciones, pide la contraseña actual y muestra el mensaje", async () => {
    await open();
    expect(screen.queryByLabelText("Contraseña actual del PDF")).toBeNull();
    type("Contraseña nueva", "nueva");
    type("Repite la contraseña", "nueva");
    await click("Proteger PDF");
    fail("job-1", ownerError);
    expect(screen.getByLabelText("Contraseña actual del PDF")).toHaveAccessibleDescription(new RegExp(OWNER));
    expect(screen.getByLabelText("Contraseña actual del PDF")).toHaveFocus();
    type("Contraseña actual del PDF", "duena");
    type("Contraseña nueva", "nueva");
    type("Repite la contraseña", "nueva");
    await click("Proteger PDF");
    expect(lastSpec().options).toEqual({ op: "protect", new_password: "nueva", password: "duena" });
    expect(JSON.stringify(useJobs.getState().jobs)).not.toContain("duena");
  });
});

describe("Desbloquear", () => {
  it("unlock_password_error_shows_field_message", async () => {
    useNav.setState({ screen: "unlock" });
    render(<UnlockScreen />);
    await drop(["C:/a.pdf"]);
    type("Contraseña de propietario", "mala");
    await click("Desbloquear PDF");
    expect(lastSpec()).toEqual({ tool: "docops", inputs: ["C:/a.pdf"], options: { op: "unlock", password: "mala" }, output: "next_to_input" });
    expect(valueOf("Contraseña de propietario")).toBe("");
    fail("job-1", ownerError);
    const field = screen.getByLabelText("Contraseña de propietario");
    expect(field).toHaveAttribute("aria-invalid", "true");
    expect(field).toHaveAccessibleDescription(new RegExp(OWNER));
    expect(screen.getAllByRole("alert")).toHaveLength(1);
    expect(JSON.stringify(useJobs.getState().jobs)).not.toContain("mala");
  });

  it("pide la contraseña para abrir, como Organizar, y la envía", async () => {
    vi.mocked(openDocument).mockImplementation(async (p, pw) => {
      if (pw !== "abre") throw new SpError({ code: "password", message: "Contraseña.", detail: null });
      return doc(p);
    });
    useNav.setState({ screen: "unlock" });
    render(<UnlockScreen />);
    await drop(["C:/a.pdf"]);
    type("Introduce la contraseña", "abre");
    await click("Abrir");
    expect(screen.queryByLabelText("Contraseña de propietario")).toBeNull();
    await click("Desbloquear PDF");
    expect(lastSpec().options).toEqual({ op: "unlock", password: "abre" });
  });

  it("tras la contraseña correcta enseña la página", async () => {
    vi.mocked(openDocument).mockImplementation(async (p, pw) => {
      if (pw !== "abre") throw new SpError({ code: "password", message: "Contraseña.", detail: null });
      return doc(p);
    });
    useNav.setState({ screen: "unlock" });
    render(<UnlockScreen />);
    await drop(["C:/a.pdf"]);
    type("Introduce la contraseña", "abre");
    await click("Abrir");
    expect(screen.getByRole("img", { name: "Página 1 de 5" })).toHaveAttribute("src", expect.stringContaining("/page/doc-1/0"));
    expect(screen.queryByText("Cargando la página…")).toBeNull();
  });

  it("un error con detalle para el usuario lo muestra", async () => {
    useNav.setState({ screen: "unlock" });
    render(<UnlockScreen />);
    await drop(["C:/a.pdf"]);
    await click("Desbloquear PDF");
    expect(lastSpec().options).toEqual({ op: "unlock" });
    fail("job-1", { code: "unsupported", message: "Este formato no está soportado.", detail: "Este PDF no está protegido.", user_detail: true });
    expect(screen.getByRole("alert")).toHaveTextContent("Este PDF no está protegido.");
  });
});

describe("Vista previa del documento", () => {
  it.each([
    ["protect", ProtectScreen],
    ["flatten", FlattenScreen],
    ["compress", CompressScreen],
    ["pdf-to-pdfa", PdfAScreen],
    ["split", SplitScreen],
    ["forms", FormsScreen],
  ] as const)("%s enseña la página del PDF elegido", async (list, Screen) => {
    useNav.setState({ screen: list });
    render(<Screen />);
    await drop(["C:/a.pdf"]);
    expect(screen.getByRole("img", { name: "Página 1 de 5" })).toHaveAttribute("src", expect.stringContaining("/page/doc-1/0"));
    expect(screen.queryByText("Cargando la página…")).toBeNull();
  });
});

describe("Aplanar y comprimir", () => {
  it("aplanar envía la operación y muestra los avisos", async () => {
    useNav.setState({ screen: "flatten" });
    render(<FlattenScreen />);
    await drop(["C:/a.pdf"]);
    await click("Aplanar PDF");
    expect(lastSpec().options).toEqual({ op: "flatten" });
    done("job-1", ["La firma digital deja de ser válida.", "No se conservan los comentarios."]);
    expect(screen.getByText("La firma digital deja de ser válida.")).toBeInTheDocument();
    expect(screen.getByText("No se conservan los comentarios.")).toBeInTheDocument();
  });

  it("compress_sends_level", async () => {
    useNav.setState({ screen: "compress" });
    render(<CompressScreen />);
    await drop(["C:/a.pdf"]);
    await click("Comprimir PDF");
    expect(lastSpec()).toEqual({ tool: "docops", inputs: ["C:/a.pdf"], options: { op: "compress", level: "normal" }, output: "next_to_input" });
    done("job-1", ["De 4,0 MB a 1,0 MB."]);
    expect(screen.getByText("De 4,0 MB a 1,0 MB.")).toBeInTheDocument();
    radio(/Fuerte/);
    await click("Comprimir PDF");
    expect(lastSpec().options).toEqual({ op: "compress", level: "strong" });
  });

  it("sin qpdf, el botón se deshabilita y lo explica", async () => {
    useCapabilities.setState({ caps: caps("missing") });
    useNav.setState({ screen: "compress" });
    render(<CompressScreen />);
    await drop(["C:/a.pdf"]);
    expect(button("Comprimir PDF")).toBeDisabled();
    expect(button("Comprimir PDF")).toHaveAccessibleDescription("Esta herramienta no está disponible en este equipo.");
  });
});

describe("Numerar", () => {
  async function open() {
    useNav.setState({ screen: "page-numbers" });
    render(<NumbersScreen />);
    await drop(["C:/a.pdf"]);
  }

  it("numbers_sends_options", async () => {
    await open();
    await click("Numerar páginas");
    expect(lastSpec().options).toEqual({ op: "page_numbers", position: "bottom_center", margin: "medium", format: "number", start: 1 });
    // La tarea anterior tiene que acabar para poder lanzar otra.
    done("job-1");
    fireEvent.change(screen.getByRole("combobox", { name: "Posición" }), { target: { value: "top_right" } });
    radio(/Amplio/);
    radio("3 de 12");
    type("Primer número", "7");
    type("Páginas (vacío = todas)", "2-4");
    await click("Numerar páginas");
    expect(lastSpec().options).toEqual({ op: "page_numbers", position: "top_right", margin: "large", format: "of_total", start: 7, pages: "2-4" });
  });

  it("la vista aproximada usa la primera página elegida y su número", async () => {
    await open();
    const preview = screen.getByRole("figure", { name: "Vista aproximada" });
    expect(preview.querySelector("img")?.getAttribute("src")).toContain("/page/doc-1/0?");
    radio("3 de 12");
    type("Páginas (vacío = todas)", "4, 3");
    expect(preview.querySelector("img")?.getAttribute("src")).toContain("/page/doc-1/2?");
    expect(preview).toHaveTextContent("1 de 2");
  });

  it("no envía rangos ni primer número inválidos", async () => {
    await open();
    type("Páginas (vacío = todas)", "9");
    expect(button("Numerar páginas")).toBeDisabled();
    type("Páginas (vacío = todas)", "");
    type("Primer número", "");
    expect(button("Numerar páginas")).toBeDisabled();
  });
});

describe("Marca de agua", () => {
  async function open(paths = ["C:/a.pdf"]) {
    useNav.setState({ screen: "watermark" });
    render(<WatermarkScreen />);
    await drop(paths);
  }

  it("con texto envía una sola entrada", async () => {
    await open();
    expect(button("Añadir marca de agua")).toBeDisabled();
    type("Texto", "BORRADOR");
    expect(screen.getByRole("figure", { name: "Vista aproximada" })).toHaveTextContent("BORRADOR");
    await click("Añadir marca de agua");
    expect(lastSpec()).toEqual({
      tool: "docops",
      inputs: ["C:/a.pdf"],
      options: { op: "watermark", content: { kind: "text", text: "BORRADOR", size_pt: 48, ink: "gray" }, layout: "center", angle: 45, opacity: 30 },
      output: "next_to_input",
    });
  });

  it("watermark_image_sends_two_inputs", async () => {
    vi.mocked(pickFiles).mockResolvedValue(["C:/logo.png"]);
    await open();
    radio("Imagen");
    expect(button("Añadir marca de agua")).toBeDisabled();
    await click("Elegir imagen");
    radio("Mosaico");
    radio("0°");
    await click("Añadir marca de agua");
    expect(lastSpec()).toEqual({
      tool: "docops",
      inputs: ["C:/a.pdf", "C:/logo.png"],
      options: { op: "watermark", content: { kind: "image", width_percent: 50 }, layout: "tile", angle: 0, opacity: 30 },
      output: "next_to_input",
    });
  });

  const imageRadio = () => screen.getByRole("radio", { name: "Imagen" });

  it("cambiar o quitar el PDF olvida la imagen y vuelve a texto", async () => {
    await open(["C:/a.pdf", "C:/logo.png"]);
    await drop(["C:/b.pdf"]);
    expect(imageRadio()).not.toBeChecked();
    expect(useWatermarkImage.getState().image).toBeNull();
    await drop(["C:/sello.png"]);
    await click("Quitar");
    expect(useWatermarkImage.getState()).toMatchObject({ kind: "text", image: null });
  });

  it("una imagen soltada junto a otro PDF se queda", async () => {
    await open(["C:/a.pdf", "C:/logo.png"]);
    await drop(["C:/sello.png", "C:/b.pdf"]);
    expect(imageRadio()).toBeChecked();
    expect(screen.getByText("sello.png")).toBeInTheDocument();
  });

  it("una imagen elegida antes que el PDF se queda", async () => {
    await open(["C:/logo.png"]);
    await drop(["C:/a.pdf"]);
    expect(screen.getByText("logo.png")).toBeInTheDocument();
  });

  it("al salir de la pantalla olvida la imagen", async () => {
    await open(["C:/a.pdf", "C:/logo.png"]);
    cleanup();
    expect(useWatermarkImage.getState()).toMatchObject({ kind: "text", image: null });
  });

  it("otro PDF reinicia el formulario y quita el resultado", async () => {
    await open();
    type("Texto", "BORRADOR");
    await click("Añadir marca de agua");
    done("job-1");
    expect(screen.getByText(/Listo/)).toBeInTheDocument();
    await drop(["C:/b.pdf"]);
    expect(valueOf("Texto")).toBe("");
    expect(screen.queryByText(/Listo/)).toBeNull();
  });

  it("los deslizadores dicen el porcentaje", async () => {
    await open();
    expect(screen.getByRole("slider", { name: "Opacidad" })).toHaveAttribute("aria-valuetext", "30 %");
  });

  it("los avisos de una misma suelta sobreviven al cambio de pantalla", async () => {
    await open();
    // Sin capacidades, el enrutado conoce los documentos y salta a «Convertir a PDF».
    act(() => useCapabilities.setState({ caps: null }));
    await drop(["C:/1.png", "C:/2.png", "C:/b.docx"]);
    expect(useNav.getState().screen).toBe("to-pdf");
    expect(useNav.getState().notice).toBe("Solo se usa una imagen; se tomó la primera.");
  });

  it("una imagen soltada en la pantalla es la de la marca", async () => {
    await open(["C:/a.pdf", "C:/foto.JPG"]);
    expect(useNav.getState().screen).toBe("watermark");
    expect(screen.getByRole("radio", { name: "Imagen" })).toBeChecked();
    expect(screen.getByText("foto.JPG")).toBeInTheDocument();
  });
});

describe("Opciones y archivo", () => {
  it("añadir el primer PDF conserva lo ya escrito", async () => {
    render(<ProtectScreen />);
    type("Contraseña nueva", "secreta1");
    await drop(["C:/a.pdf"]);
    expect(valueOf("Contraseña nueva")).toBe("secreta1");
  });

  it("quitar el PDF reinicia las opciones", async () => {
    render(<ProtectScreen />);
    await drop(["C:/a.pdf"]);
    type("Contraseña nueva", "secreta1");
    await click("Quitar");
    expect(valueOf("Contraseña nueva")).toBe("");
  });
});

describe("PDF a PDF/A", () => {
  it("dice qué hace y cuándo no se puede; envía pdf_a sin opciones y enseña los avisos", async () => {
    useNav.setState({ screen: "pdf-to-pdfa" });
    render(<PdfAScreen />);
    expect(button("Convertir a PDF/A")).toBeDisabled();
    const text = document.body.textContent ?? "";
    expect(text).toMatch(/PDF\/A-2b/);
    expect(text).toMatch(/LaTeX/);
    expect(text).toMatch(/no se guarda nada y te decimos por qué/);
    await drop(["C:/a.pdf"]);
    await click("Convertir a PDF/A");
    expect(lastSpec()).toEqual({ tool: "docops", inputs: ["C:/a.pdf"], options: { op: "pdf_a" }, output: "next_to_input" });
    done("job-1", ["Se quitó el JavaScript del documento."]);
    await flush();
    expect(screen.getByText("Se quitó el JavaScript del documento.")).toBeInTheDocument();
  });

  it("un rechazo sale con su motivo", async () => {
    useNav.setState({ screen: "pdf-to-pdfa" });
    render(<PdfAScreen />);
    await drop(["C:/a.pdf"]);
    await click("Convertir a PDF/A");
    const why = "La fuente «CMR10» es Type 1 incrustada: no se puede comprobar para PDF/A.";
    fail("job-1", { code: "unsupported", message: "No admitido.", detail: why, user_detail: true });
    await flush();
    expect(screen.getByRole("alert")).toHaveTextContent(why);
  });

  it("un PDF protegido con contraseña no se envía: hay que desbloquearlo antes", async () => {
    useNav.setState({ screen: "pdf-to-pdfa" });
    render(<PdfAScreen />);
    await drop(["C:/a.pdf"]);
    const [item] = useOrganize.getState().lists["pdf-to-pdfa"];
    act(() => useOrganize.setState((s) => ({ lists: { ...s.lists, "pdf-to-pdfa": [{ ...item, password: "abc" }] } })));
    expect(button("Convertir a PDF/A")).toBeDisabled();
    expect(screen.getByText(PDFA_ENCRYPTED)).toBeInTheDocument();
  });
});
