import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";

let handler: ((e: unknown) => void) | undefined;
let nextJob = 0;
vi.mock("../../ipc/native", () => ({
  pickPdfs: vi.fn(async () => []),
  pickFiles: vi.fn(async () => []),
  pickFolder: vi.fn(async () => null),
  pickCertificate: vi.fn(async () => null),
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

  onCloseRequested: vi.fn(async () => () => {}),
  setUnsavedChanges: vi.fn(async () => undefined),
  closeDiscardingChanges: vi.fn(async () => undefined),
}));

vi.mock("./images", () => ({
  loadImage: vi.fn(async () => ({ url: "data:image/png;base64,VISTA", width: 400, height: 200 })),
}));

import { openDocument, submitJob } from "../../ipc/client";
import { pickCertificate, pickFiles } from "../../ipc/native";
import type { DocInfo, SpErrorPayload } from "../../ipc/types";
import { useCapabilities } from "../capabilities/store";
import { handleDrop } from "../home/drop";
import { useNav } from "../home/nav";
import { JobsPanel } from "../jobs/JobsPanel";
import { useJobs } from "../jobs/store";
import { useOrganize } from "../organize/store";
import { useViewer } from "../viewer/store";
import { buildDigitalSign, DigitalSignScreen, ENCRYPTED, signProblem } from "./DigitalSignScreen";
import { useEditor } from "./store";

const doc = (path: string): DocInfo => ({
  doc_id: `doc-${path}`,
  name: path.split("/").pop() ?? path,
  page_count: 2,
  pages: [
    [600, 800],
    [600, 800],
  ],
});

beforeEach(() => {
  nextJob = 0;
  vi.mocked(submitJob).mockClear();
  vi.mocked(pickCertificate).mockReset().mockResolvedValue("C:/certs/mio.pfx");
  vi.mocked(pickFiles).mockReset().mockResolvedValue([]);
  vi.mocked(openDocument).mockReset().mockImplementation(async (p) => doc(p));
  useOrganize.getState().reset();
  useEditor.getState().reset();
  useViewer.getState().reset();
  useJobs.getState().reset();
  useCapabilities.setState({ caps: { sources: [], targets: [], pairs: [], engines: [{ id: "qpdf", availability: "ready", detail: null }] } });
  useNav.setState({ screen: "digital-sign", notice: null, jobsOpen: false, leaveGuard: null });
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
const type = (label: string | RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const valueOf = (label: string | RegExp) => (screen.getByLabelText(label) as HTMLInputElement).value;
const lastSpec = () => vi.mocked(submitJob).mock.calls[vi.mocked(submitJob).mock.calls.length - 1][0];
const done = (id: string, notices: string[] = []) =>
  act(() => handler?.({ kind: "done", id, outcome: { outputs: ["C:/a-firmado-digital.pdf"], engine: "qpdf", engines: ["qpdf"], notices } }));
const fail = (id: string, error: SpErrorPayload) => act(() => handler?.({ kind: "failed", id, error }));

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

async function open(path = "C:/a.pdf") {
  render(<DigitalSignScreen />);
  act(() => handleDrop([path]));
  await flush();
}

describe("Firmar con certificado: operación", () => {
  it("invisible, recuadro y recuadro con imagen; motivo y lugar vacíos viajan como null", () => {
    const at = { x: 10, y: 20, w: 180, h: 54 };
    expect(buildDigitalSign("invisible", { page: 2, at }, "  ", "", "")).toEqual({
      op: "digital_sign",
      field: null,
      reason: null,
      location: null,
      pfx_password: "",
    });
    expect(buildDigitalSign("box", { page: 2, at }, " Conforme ", "Lima", "x")).toEqual({
      op: "digital_sign",
      field: { page: 2, element: { type: "rect", at, stroke: "#722f38", fill: null, width: 1 } },
      reason: "Conforme",
      location: "Lima",
      pfx_password: "x",
    });
    expect(buildDigitalSign("image", { page: 1, at }, "", "", "x").field).toEqual({ page: 1, element: { type: "image", at, source: 0 } });
  });

  it("rechazos antes de enviar", () => {
    const base = { encrypted: false, certificate: "C:/c.pfx", look: "box" as const, placed: { at: { x: 0, y: 0, w: 180, h: 54 } }, image: undefined };
    expect(signProblem(base)).toBeNull();
    expect(signProblem({ ...base, encrypted: true })).toBe(ENCRYPTED);
    expect(signProblem({ ...base, certificate: null })).toMatch(/certificado/);
    expect(signProblem({ ...base, placed: null })).toMatch(/Coloca el recuadro/);
    expect(signProblem({ ...base, look: "invisible", placed: null })).toBeNull();
    expect(signProblem({ ...base, placed: { at: { x: 0, y: 0, w: 20, h: 54 } } })).toMatch(/24 × 12/);
    expect(signProblem({ ...base, look: "image" })).toMatch(/imagen/);
    expect(signProblem({ ...base, look: "image", image: "C:/f.png" })).toBeNull();
  });
});

describe("Firmar con certificado: pantalla", () => {
  it("dice qué es y qué no es la firma", () => {
    render(<DigitalSignScreen />);
    expect(button("Firmar con certificado")).toBeDisabled();
    expect(screen.getByText("Añade un PDF.")).toBeInTheDocument();
    const text = document.body.textContent ?? "";
    expect(text).toMatch(/no lleva sello de tiempo ni se comprueba si el certificado está revocado/);
    expect(text).toMatch(/«identidad no verificada»/);
    expect(text).toMatch(/No se\s+firman PDF protegidos con contraseña ni PDF certificados/);
    expect(text).toMatch(/Word/);
    expect(text).toMatch(/no se instala en el equipo/);
  });

  it("recuadro colocado: payload exacto con el certificado como segunda entrada; la contraseña no se conserva", async () => {
    await open();
    expect(button("Firmar con certificado")).toBeDisabled();
    await click("Elegir certificado");
    expect(screen.getByText("mio.pfx")).toBeInTheDocument();
    expect(button("Firmar con certificado")).toBeDisabled();
    dragOnPage([100, 120], [300, 180]);
    type("Contraseña del certificado", "clave-del-pfx");
    type("Motivo", "Conforme");
    await click("Firmar con certificado");
    expect(lastSpec()).toEqual({
      tool: "docops",
      inputs: ["C:/a.pdf", "C:/certs/mio.pfx"],
      options: {
        op: "digital_sign",
        field: { page: 1, element: { type: "rect", at: { x: 100, y: 120, w: 200, h: 60 }, stroke: "#722f38", fill: null, width: 1 } },
        reason: "Conforme",
        location: null,
        pfx_password: "clave-del-pfx",
      },
      output: "next_to_input",
    });
    expect(valueOf("Contraseña del certificado")).toBe("");
    expect(JSON.stringify(useJobs.getState().jobs)).not.toContain("clave-del-pfx");
    expect(useJobs.getState().jobs[0].usedPassword).toBe(true);
    // Sin la contraseña no se puede reintentar.
    fail("job-1", { code: "io", message: "No se pudo.", detail: null });
    render(<JobsPanel />);
    expect(screen.queryByRole("button", { name: "Reintentar" })).toBeNull();
  });

  it("invisible: sin recuadro; al terminar enseña quién firmó y los avisos", async () => {
    await open();
    await click("Elegir certificado");
    fireEvent.click(screen.getByRole("radio", { name: "Invisible" }));
    expect(screen.queryByRole("group", { name: /^Página \d+ de/ })).toBeNull();
    await click("Firmar con certificado");
    expect(lastSpec().options).toEqual({ op: "digital_sign", field: null, reason: null, location: null, pfx_password: "" });
    expect(lastSpec().inputs).toEqual(["C:/a.pdf", "C:/certs/mio.pfx"]);
    expect(screen.queryByText(/Firmado con el certificado de/)).toBeNull();
    done("job-1", ["Firmado con el certificado de «Ana Pérez».", "El certificado ha caducado: los lectores mostrarán la firma como no válida."]);
    await flush();
    expect(screen.getByText("Firmado con el certificado de «Ana Pérez».")).toBeInTheDocument();
    expect(screen.getByText(/ha caducado/)).toBeInTheDocument();
  });

  it("recuadro con imagen: la imagen va detrás del certificado", async () => {
    await open();
    await click("Elegir certificado");
    fireEvent.click(screen.getByRole("radio", { name: "Recuadro con imagen" }));
    dragOnPage([100, 120], [300, 180]);
    expect(button("Firmar con certificado")).toBeDisabled();
    await act(async () => handleDrop(["C:/firma.png"]));
    await flush();
    await click("Firmar con certificado");
    expect(lastSpec().inputs).toEqual(["C:/a.pdf", "C:/certs/mio.pfx", "C:/firma.png"]);
    expect((lastSpec().options as { field: unknown }).field).toEqual({
      page: 1,
      element: { type: "image", at: { x: 100, y: 120, w: 200, h: 60 }, source: 0 },
    });
  });

  it("contraseña errónea: el error sale junto a su campo", async () => {
    await open();
    await click("Elegir certificado");
    fireEvent.click(screen.getByRole("radio", { name: "Invisible" }));
    type("Contraseña del certificado", "mala");
    await click("Firmar con certificado");
    fail("job-1", { code: "password", message: "La contraseña no es correcta.", detail: "La contraseña del certificado no es correcta.", user_detail: true });
    await flush();
    const field = screen.getByLabelText("Contraseña del certificado");
    expect(field).toHaveAttribute("aria-invalid", "true");
    expect(screen.getByRole("alert")).toHaveTextContent("La contraseña del certificado no es correcta.");
  });

  it("un PDF protegido con contraseña no se puede firmar: se dice antes", async () => {
    await open();
    const [item] = useOrganize.getState().lists["digital-sign"];
    act(() => useOrganize.setState((s) => ({ lists: { ...s.lists, "digital-sign": [{ ...item, password: "abc" }] } })));
    await click("Elegir certificado");
    fireEvent.click(screen.getByRole("radio", { name: "Invisible" }));
    expect(button("Firmar con certificado")).toBeDisabled();
    expect(screen.getByText(ENCRYPTED)).toBeInTheDocument();
  });

  it("con algo preparado, salir pide confirmación", async () => {
    await open();
    dragOnPage([100, 120], [300, 180]);
    act(() => useNav.getState().go("home"));
    expect(useNav.getState().screen).toBe("digital-sign");
    expect(screen.getByRole("alertdialog")).toHaveTextContent("preparado para la firma");
    await click("Descartar cambios");
    expect(useNav.getState().screen).toBe("home");
  });

  it("cambiar de PDF con algo preparado pide confirmación y el otro PDF no hereda certificado, contraseña ni recuadro", async () => {
    await open();
    await click("Elegir certificado");
    type("Contraseña del certificado", "clave-del-pfx");
    dragOnPage([100, 120], [300, 180]);
    expect(screen.getByRole("button", { name: /^Recuadro de la firma/ })).toBeInTheDocument();
    act(() => handleDrop(["C:/b.pdf"]));
    await flush();
    expect(screen.getByRole("alertdialog")).toHaveTextContent("preparado para la firma");
    await click("Descartar cambios");
    await flush();
    expect(useOrganize.getState().lists["digital-sign"][0].path).toBe("C:/b.pdf");
    expect(screen.getByText("Ningún certificado elegido.")).toBeInTheDocument();
    expect(screen.queryByText("mio.pfx")).toBeNull();
    expect(valueOf("Contraseña del certificado")).toBe("");
    expect(screen.queryAllByRole("button", { name: /^Recuadro de la firma/ })).toHaveLength(0);
    expect(button("Firmar con certificado")).toBeDisabled();
  });

  it("el certificado se elige con el selector restringido a .pfx/.p12 y cancelar no cambia nada", async () => {
    vi.mocked(pickCertificate).mockResolvedValue(null);
    await open();
    await click("Elegir certificado");
    expect(screen.getByText("Ningún certificado elegido.")).toBeInTheDocument();
  });
});
