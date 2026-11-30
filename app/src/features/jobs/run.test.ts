import { beforeEach, describe, expect, it, vi } from "vitest";

const order: string[] = [];
let handler: ((e: unknown) => void) | undefined;
vi.mock("../../ipc/client", () => ({
  onJobEvent: vi.fn(async (h: (e: unknown) => void) => {
    order.push("listen");
    handler = h;
    return () => {};
  }),
  submitJob: vi.fn(async () => {
    order.push("submit");
    return "job-1";
  }),
}));

import { retry, retryWith, runJob } from "./run";
import { submitJob } from "../../ipc/client";
import { useJobs } from "./store";

beforeEach(() => {
  order.length = 0;
  useJobs.getState().reset();
});

describe("runJob", () => {
  it("se suscribe antes de enviar y registra la tarea con su título", async () => {
    const id = await runJob({ tool: "convert", inputs: ["C:\\a.jpg"], output: "next_to_input" }, "Imágenes a PDF");
    expect(id).toBe("job-1");
    expect(order).toEqual(["listen", "submit"]);
    expect(useJobs.getState().jobs[0]).toMatchObject({ id: "job-1", titulo: "Imágenes a PDF" });
  });

  it("los eventos recibidos alimentan el almacén y disparan onDone", async () => {
    const onDone = vi.fn();
    await runJob({ tool: "convert", inputs: [], output: "next_to_input" }, "x", onDone);
    handler?.({ kind: "done", id: "job-1", outcome: { outputs: ["C:\\o.pdf"], engine: "image", engines: ["image"] } });
    expect(useJobs.getState().jobs[0].estado).toBe("hecho");
    expect(onDone).toHaveBeenCalledWith(["C:\\o.pdf"]);
  });
});

describe("retryWith", () => {
  it("reenvía el mismo trabajo con engine_mode y conserva título y callbacks", async () => {
    const onDone = vi.fn();
    const spec = { tool: "convert", inputs: ["C:\\a.docx"], options: { to: "pdf" }, output: "next_to_input" as const };
    await runJob(spec, "Documento a PDF", onDone);
    vi.mocked(submitJob).mockResolvedValueOnce("job-2");
    const id = await retryWith("job-1", "libre_office");
    expect(id).toBe("job-2");
    expect(submitJob).toHaveBeenLastCalledWith({ ...spec, options: { to: "pdf", engine_mode: "libre_office" } });
    const retried = useJobs.getState().jobs.find((j) => j.id === "job-2");
    expect(retried).toMatchObject({ titulo: "Documento a PDF" });
    expect(retried?.onDone).toBe(onDone);
  });

  it("«Reintentar» reenvía el spec original sin tocar el motor fijado", async () => {
    const spec = {
      tool: "convert",
      inputs: ["C:\\a.docx"],
      options: { to: "pdf", engine_mode: "libre_office" },
      output: "next_to_input" as const,
    };
    await runJob(spec, "Documento a PDF");
    vi.mocked(submitJob).mockResolvedValueOnce("job-3");
    expect(await retry("job-1")).toBe("job-3");
    expect(submitJob).toHaveBeenLastCalledWith(spec);
  });

  it("una tarea desconocida no reenvía nada", async () => {
    vi.mocked(submitJob).mockClear();
    expect(await retryWith("nope", "auto")).toBeNull();
    expect(await retry("nope")).toBeNull();
    expect(submitJob).not.toHaveBeenCalled();
  });
});
