import { create } from "zustand";
import {
  sessionApply, sessionClose, sessionOpen, sessionRedo, sessionStatus, sessionUndo,
  type SessionCursor,
} from "../../ipc/client";
import { pickFolder, pickPdfs } from "../../ipc/native";
import type { JobSpec } from "../../ipc/types";
import { useNav } from "../home/nav";
import { useJobs } from "../jobs/store";
import { errorText } from "../ocr/store";
import { useOrganize, type ListId, type PdfItem } from "../organize/store";

export type Tool = ListId | "ocr-pdf" | "from-pdf" | "pdf-to-images";

export const exportsCopy = (tool: Tool) =>
  ["pdf-to-pdfa", "protect", "digital-sign", "redact", "split", "from-pdf", "pdf-to-images"].includes(tool);

interface Workspace {
  cursor: SessionCursor | null;
  tool: Tool;
  waiting: boolean;
  jobId: string | null;
  output: string | null;
  message: string;
  error: string;
}

const initial: Workspace = {
  cursor: null, tool: "edit", waiting: false, jobId: null, output: null, message: "", error: "",
};
export const useSession = create<Workspace>(() => initial);
const update = useSession.setState;
export const isSession = (path?: string | null) => path?.startsWith("sp-session://") ?? false;

let restore: (() => void) | undefined;

/** Presta la lista a una sola herramienta y restaura sus entradas anteriores al salir. */
function show(cursor: SessionCursor, tool: Tool) {
  restore?.();
  const nav = useNav.getState();
  if (tool === "ocr-pdf" || tool === "from-pdf" || tool === "pdf-to-images") {
    const key = tool === "ocr-pdf" ? "pdfForOcr" : tool === "from-pdf" ? "pdfForOffice" : "pdfForImages";
    const prior = nav[key];
    useNav.setState({ [key]: cursor.handle });
    restore = () => useNav.setState({ [key]: prior });
  } else {
    const store = useOrganize.getState();
    const prior: PdfItem[] = store.lists[tool];
    useOrganize.setState({ lists: { ...store.lists, [tool]: [] } });
    store.add(tool, [cursor.handle]);
    restore = () => {
      store.clear(tool);
      useOrganize.setState((s) => ({ lists: { ...s.lists, [tool]: prior } }));
    };
  }
  update({ cursor, tool, error: "", output: null, message: "" });
  useNav.setState({ screen: tool, notice: null, jobsOpen: false });
}

export function changeTool(tool: Tool) {
  const { cursor, waiting, tool: current } = useSession.getState();
  if (!cursor || waiting || current === tool) return;
  const move = () => show(cursor, tool);
  const guard = useNav.getState().leaveGuard;
  if (guard) guard(move);
  else move();
}

export function report(error: unknown) {
  const message = errorText(error, "No se pudo completar la operación. El documento anterior sigue disponible.");
  if (useSession.getState().cursor) update({ error: message });
  else {
    update(initial);
    useNav.getState().setNotice(message);
  }
}

export async function startSession() {
  if (useSession.getState().waiting || useSession.getState().cursor) return;
  update({ waiting: true });
  try {
    const [path] = await pickPdfs(false);
    if (path) {
      const cursor = await sessionOpen(path);
      show(cursor, "edit");
      update({ message: "Aplica los cambios de cada herramienta. Solo Finalizar o Exportar crea una copia." });
    }
  } catch (e) {
    report(e);
  } finally {
    update({ waiting: false });
  }
}

export async function historyStep(direction: "undo" | "redo") {
  const { cursor, waiting } = useSession.getState();
  if (!cursor || waiting) return;
  update({ waiting: true });
  try {
    show(await (direction === "undo" ? sessionUndo(cursor) : sessionRedo(cursor)), "edit");
  } catch (e) {
    report(e);
  } finally {
    update({ waiting: false });
  }
}

export async function endSession(discard: boolean): Promise<boolean> {
  const { cursor, waiting } = useSession.getState();
  if (!cursor || waiting) return false;
  update({ waiting: true });
  try {
    await sessionClose(cursor, discard);
    restore?.();
    restore = undefined;
    update(initial);
    useNav.setState({ screen: "home", jobsOpen: false, notice: null });
    return true;
  } catch (e) {
    report(e);
    update({ waiting: false });
    return false;
  }
}

async function completed(cursor: SessionCursor, outputs: string[], notices: string[]) {
  try {
    const next = await sessionStatus(cursor.session);
    if (useSession.getState().cursor?.session !== cursor.session) return;
    if (next.revision !== cursor.revision) show(next, "edit");
    update({
      cursor: next, waiting: false, jobId: null, error: "", output: outputs[0] ?? null,
      message: [outputs.length ? "Copia guardada." : "Cambio aplicado. Puedes seguir trabajando.", ...notices].join(" "),
    });
  } catch (e) {
    report(e);
    update({ waiting: false, jobId: null });
  }
}

/** También cubre el caso en que la cola termina antes de la respuesta IPC. */
export async function track(cursor: SessionCursor, title: string, submit: () => Promise<string>) {
  if (useSession.getState().waiting) throw new Error("Hay una tarea en curso.");
  update({ waiting: true, error: "", output: null, message: "" });
  try {
    const id = await submit();
    update({ jobId: id });
    const jobs = useJobs.getState();
    jobs.register(id, title);
    const inspect = () => {
      const job = useJobs.getState().jobs.find((j) => j.id === id);
      if (!job || job.estado === "en-curso" || job.estado === "en-cola") return;
      off();
      if (job.estado === "hecho") void completed(cursor, job.outputs, job.notices);
      else update({
        waiting: false, jobId: null,
        error: job.estado === "cancelado" ? "Tarea cancelada. Se conserva la versión anterior." :
          job.error ? errorText(job.error, "No se pudo aplicar el cambio.") : "No se pudo aplicar el cambio.",
      });
    };
    const off = useJobs.subscribe(inspect);
    inspect();
    return id;
  } catch (e) {
    report(e);
    update({ waiting: false, jobId: null });
    throw e;
  }
}

export async function applySession(spec: JobSpec, title: string) {
  const { cursor, tool } = useSession.getState();
  if (!cursor || !spec.inputs.includes(cursor.handle)) {
    throw new Error("El documento ya no es el de esta sesión.");
  }
  const steps = spec.options?.steps;
  const permanent = Array.isArray(steps) && steps.some((step: unknown) =>
    typeof step === "object" && step !== null && "op" in step && step.op === "apply_redactions");
  if ((exportsCopy(tool) || permanent) && spec.output === "next_to_input") {
    const folder = await pickFolder();
    if (!folder) throw new Error("Se canceló la elección de carpeta.");
    spec = { ...spec, output: { folder } };
  }
  return track(cursor, title, () => sessionApply(cursor, spec));
}
