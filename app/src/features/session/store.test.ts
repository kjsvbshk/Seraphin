import { afterEach, beforeEach, expect, it, vi } from "vitest";
import * as ipc from "../../ipc/client";
import { pickFolder, pickPdfs } from "../../ipc/native";
import { useNav } from "../home/nav";
import { useJobs } from "../jobs/store";
import { runJob } from "../jobs/run";
import { useOrganize } from "../organize/store";
import { changeTool, endSession, historyStep, startSession, useSession } from "./store";

vi.mock("../../ipc/client", async (importOriginal) => ({
  ...await importOriginal<typeof ipc>(),
  onJobEvent: vi.fn(async () => () => {}),
  openDocument: vi.fn(async () => ({ doc_id: "doc", page_count: 1, pages: [{ width: 200, height: 300 }] })),
  closeDocument: vi.fn(async () => {}),
  sessionOpen: vi.fn(), sessionApply: vi.fn(), sessionStatus: vi.fn(),
  sessionClose: vi.fn(), sessionUndo: vi.fn(), sessionRedo: vi.fn(), submitJob: vi.fn(),
}));
vi.mock("../../ipc/native", () => ({ pickFolder: vi.fn(), pickPdfs: vi.fn() }));

const cursor = {
  name: "informe.pdf", handle: "sp-session://a/b/informe.pdf", revision: "b", session: "a",
  can_undo: false, can_redo: false, busy: false, dirty: false,
};
const next = { ...cursor, handle: "sp-session://a/c/informe.pdf", revision: "c", can_undo: true, dirty: true };
const base = { tool: "docops", inputs: [cursor.handle], output: "next_to_input" as const };
const done = (id: string, outputs: string[]) => useJobs.getState().apply({
  id, kind: "done", outcome: { outputs, engine: null, engines: [] },
});
const state = useSession.getState;

beforeEach(async () => {
  vi.clearAllMocks();
  vi.mocked(pickPdfs).mockResolvedValue(["informe.pdf"]);
  vi.mocked(ipc.sessionOpen).mockResolvedValue(cursor);
  useOrganize.getState().add("edit", ["anterior.pdf"]);
  await startSession();
});

afterEach(async () => {
  await endSession(true);
  useOrganize.getState().reset();
  useJobs.setState({ jobs: [] });
});

it("encadena cambios sin publicar temporales y recupera la lista al cerrar", async () => {
  changeTool("page-numbers");
  expect(useOrganize.getState().lists["page-numbers"][0].path).toBe(cursor.handle);
  const spec = { ...base, options: { op: "page_numbers" } };
  vi.mocked(ipc.sessionStatus).mockResolvedValue(next);
  vi.mocked(ipc.sessionApply).mockImplementationOnce(async () => {
    done("uno", []);
    return "uno";
  });
  await runJob(spec, "Numerar");
  await vi.waitFor(() => expect(state().cursor).toEqual(next));
  expect(ipc.sessionApply).toHaveBeenCalledWith(cursor, spec);
  expect(ipc.submitJob).not.toHaveBeenCalled();
  expect(pickFolder).not.toHaveBeenCalled();
  expect(useJobs.getState().jobs[0].spec).toBeNull();
  expect(useOrganize.getState().lists.edit[0].path).toBe(next.handle);
  await expect(runJob(spec, "Obsoleto")).rejects.toThrow();
  changeTool("ocr-pdf");
  expect(useNav.getState().pdfForOcr).toBe(next.handle);
  vi.mocked(ipc.sessionUndo).mockResolvedValue({ ...cursor, can_redo: true });
  await historyStep("undo");
  expect(state().cursor?.handle).toBe(cursor.handle);
  vi.mocked(ipc.sessionRedo).mockResolvedValue(next);
  await historyStep("redo");
  expect(state().cursor?.handle).toBe(next.handle);
  await endSession(true);
  expect(useOrganize.getState().lists.edit[0].path).toBe("anterior.pdf");
  expect(pickPdfs).toHaveBeenCalledTimes(1);
});

it("una cancelación conserva la versión e impide cambiar de herramienta durante el trabajo", async () => {
  vi.mocked(ipc.sessionApply).mockResolvedValue("dos");
  await runJob({ ...base, options: { op: "compress" } }, "Comprimir");
  changeTool("sign");
  expect(state().tool).toBe("edit");
  expect(await endSession(true)).toBe(false);
  useJobs.getState().apply({ kind: "cancelled", id: "dos" });
  expect(state()).toMatchObject({ waiting: false, cursor });
  expect(state().error).toContain("cancelada");
});

it("requiere un destino para exportar y conserva el PDF activo", async () => {
  changeTool("protect");
  vi.mocked(pickFolder).mockResolvedValue("destino");
  vi.mocked(ipc.sessionApply).mockResolvedValue("tres");
  vi.mocked(ipc.sessionStatus).mockResolvedValue(cursor);
  const spec = { ...base, options: { op: "protect", new_password: "prueba" } };
  await runJob(spec, "Proteger");
  expect(ipc.sessionApply).toHaveBeenCalledWith(cursor, { ...spec, output: { folder: "destino" } });
  done("tres", ["protegido.pdf"]);
  await vi.waitFor(() => expect(state().waiting).toBe(false));
  expect(state()).toMatchObject({ cursor, output: "protegido.pdf" });
  expect(JSON.stringify(useJobs.getState().jobs)).not.toContain("prueba");
});
