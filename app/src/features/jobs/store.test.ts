import { beforeEach, describe, expect, it, vi } from "vitest";
import { engineLabel, scrubSpec, useJobs } from "./store";

const S = () => useJobs.getState();

beforeEach(() => S().reset());

describe("useJobs", () => {
  it("Queued → Progress → Done deja hecho con salidas y motor", () => {
    S().register("j1", "Imágenes a PDF");
    S().apply({ kind: "queued", id: "j1" });
    expect(S().jobs[0].estado).toBe("en-cola");
    S().apply({ kind: "progress", id: "j1", fraction: 0.5, stage: "creando PDF" });
    expect(S().jobs[0]).toMatchObject({ estado: "en-curso", fraction: 0.5, stage: "creando PDF" });
    S().apply({ kind: "done", id: "j1", outcome: { outputs: ["C:\\o.pdf"], engine: "image", engines: ["image"] } });
    expect(S().jobs[0]).toMatchObject({
      estado: "hecho", fraction: 1, outputs: ["C:\\o.pdf"], engine: "image", engines: ["image"], titulo: "Imágenes a PDF",
    });
  });

  it("Done conserva los avisos del resultado", () => {
    S().register("jn", "ZIP a PDF");
    S().apply({ kind: "done", id: "jn", outcome: { outputs: ["C:\\o.pdf"], engine: null, engines: [], notices: ["Se omitió 1 archivo no compatible: x.exe"] } });
    expect(S().jobs[0].notices).toEqual(["Se omitió 1 archivo no compatible: x.exe"]);
  });

  it("Failed deja el mensaje de error", () => {
    S().register("j2", "PDF a PNG");
    S().apply({ kind: "failed", id: "j2", error: { code: "io", message: "No se pudo.", detail: null } });
    expect(S().jobs[0].estado).toBe("error");
    expect(S().jobs[0].error?.message).toBe("No se pudo.");
  });

  it("Cancelled deja cancelado", () => {
    S().register("j3", "x");
    S().apply({ kind: "cancelled", id: "j3" });
    expect(S().jobs[0].estado).toBe("cancelado");
  });

  it("un evento llegado antes de register crea la tarea y el título se completa después", () => {
    S().apply({ kind: "queued", id: "j4" });
    expect(S().jobs).toHaveLength(1);
    S().register("j4", "Mi tarea");
    expect(S().jobs).toHaveLength(1);
    expect(S().jobs[0].titulo).toBe("Mi tarea");
  });

  it("una tarea terminada no vuelve a en curso por un progreso tardío", () => {
    S().register("j5", "x");
    S().apply({ kind: "done", id: "j5", outcome: { outputs: [], engine: null, engines: [] } });
    S().apply({ kind: "progress", id: "j5", fraction: 0.2, stage: "s" });
    expect(S().jobs[0].estado).toBe("hecho");
  });

  it("las más recientes primero", () => {
    S().register("a", "A");
    S().register("b", "B");
    expect(S().jobs.map((j) => j.id)).toEqual(["b", "a"]);
  });

  it("un done duplicado no repite onDone", () => {
    const cb = vi.fn();
    S().register("d", "x", cb);
    const done = { kind: "done" as const, id: "d", outcome: { outputs: ["o.pdf"], engine: null, engines: [] } };
    S().apply(done);
    S().apply(done);
    expect(cb).toHaveBeenCalledTimes(1);
  });

  it("clearFinished deja solo las activas", () => {
    S().register("a", "A");
    S().register("b", "B");
    S().apply({ kind: "cancelled", id: "a" });
    S().clearFinished();
    expect(S().jobs.map((j) => j.id)).toEqual(["b"]);
  });
});

describe("useJobs: reintento y fallos", () => {
  const spec = { tool: "convert", inputs: ["C:\\a.pdf"], options: { to: "png", password: "secreta" }, output: "next_to_input" as const };

  it("guarda el JobSpec sin la contraseña", () => {
    S().register("r1", "PDF a PNG", undefined, { spec });
    const saved = S().jobs[0].spec;
    expect(saved?.inputs).toEqual(["C:\\a.pdf"]);
    expect(saved?.options).toEqual({ to: "png" });
    expect(JSON.stringify(S().jobs[0])).not.toContain("secreta");
  });

  it("scrubSpec quita password y passwords, y usedPassword se marca con ambos", () => {
    const org = { tool: "organize", inputs: ["C:\\a.pdf", "C:\\b.pdf"], options: { op: "merge", passwords: [null, "secreta"] }, output: "next_to_input" as const };
    expect(scrubSpec(org).options).toEqual({ op: "merge" });
    expect(scrubSpec(spec).options).toEqual({ to: "png" });
    S().register("o1", "Unir", undefined, { spec: org });
    expect(S().jobs[0].usedPassword).toBe(true);
    expect(JSON.stringify(S().jobs[0])).not.toContain("secreta");
    S().register("o2", "Unir", undefined, { spec });
    expect(S().jobs.find((j) => j.id === "o2")?.usedPassword).toBe(true);
    S().register("o3", "Unir", undefined, { spec: { ...org, options: { op: "merge" } } });
    expect(S().jobs.find((j) => j.id === "o3")?.usedPassword).toBe(false);
  });

  it("también quita new_password", () => {
    const doc = { tool: "docops", inputs: ["C:\\a.pdf"], options: { op: "protect", new_password: "secreta" }, output: "next_to_input" as const };
    expect(scrubSpec(doc).options).toEqual({ op: "protect" });
    S().register("n1", "Proteger", undefined, { spec: doc });
    expect(S().jobs[0].usedPassword).toBe(true);
    expect(JSON.stringify(S().jobs[0])).not.toContain("secreta");
  });

  it("también quita la contraseña del certificado (pfx_password), aunque sea vacía", () => {
    const doc = {
      tool: "docops",
      inputs: [String.raw`C:\a.pdf`, String.raw`C:\c.pfx`],
      options: { op: "digital_sign", reason: "Conforme", pfx_password: "secreta-del-pfx" },
      output: "next_to_input" as const,
    };
    expect(scrubSpec(doc).options).toEqual({ op: "digital_sign", reason: "Conforme" });
    S().register("d1", "Firmar con certificado", undefined, { spec: doc });
    expect(S().jobs[0].usedPassword).toBe(true);
    expect(JSON.stringify(S().jobs[0])).not.toContain("secreta-del-pfx");
    const empty = { ...doc, options: { op: "digital_sign", pfx_password: "" } };
    expect(scrubSpec(empty).options).toEqual({ op: "digital_sign" });
  });

  it("onFailed se invoca una vez con el error", () => {
    const cb = vi.fn();
    S().register("r2", "x", undefined, { onFailed: cb });
    const err = { code: "password" as const, message: "Protegido.", detail: null };
    S().apply({ kind: "failed", id: "r2", error: err });
    S().apply({ kind: "failed", id: "r2", error: err });
    expect(cb).toHaveBeenCalledTimes(1);
    expect(cb).toHaveBeenCalledWith(err);
  });

  it("si el fallo llega antes de registrar, onFailed se ejecuta al registrar", () => {
    const cb = vi.fn();
    const err = { code: "io" as const, message: "No.", detail: null };
    S().apply({ kind: "failed", id: "r3", error: err });
    S().register("r3", "x", undefined, { onFailed: cb });
    expect(cb).toHaveBeenCalledWith(err);
  });

  it("varias entradas con motores distintos conservan la lista", () => {
    S().register("r4", "x");
    S().apply({ kind: "done", id: "r4", outcome: { outputs: ["a", "b"], engine: "ms_office", engines: ["ms_office", "libre_office"] } });
    expect(S().jobs[0].engines).toEqual(["ms_office", "libre_office"]);
  });
});

describe("engineLabel", () => {
  it("nombra el motor del navegador integrado en español", () => {
    expect(engineLabel("web_view")).toBe("Navegador integrado");
    // El mismo nombre que en el botón «Reintentar con el motor de Seraphin».
    expect(engineLabel("reflow")).toBe("Motor de Seraphin");
    expect(engineLabel("tesseract")).toBe("OCR");
    expect(engineLabel(null)).toBeNull();
  });
});
