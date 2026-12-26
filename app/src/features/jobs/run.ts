import type { UnlistenFn } from "@tauri-apps/api/event";
import { onJobEvent, submitJob } from "../../ipc/client";
import type { EngineMode, JobSpec, SpErrorPayload } from "../../ipc/types";
import { applySession, isSession, useSession } from "../session/store";
import { useJobs } from "./store";

let listening: Promise<UnlistenFn> | null = null;

/** Suscripción única a `job://event`; los eventos emitidos antes de suscribirse se pierden. */
export function ensureJobsListener(): Promise<UnlistenFn> {
  listening ??= onJobEvent((e) => useJobs.getState().apply(e)).catch((err: unknown) => {
    listening = null;
    throw err;
  });
  return listening;
}

/** Envía una tarea asegurando antes la suscripción; devuelve su id. Lanza `SpError` si Rust la rechaza. */
export async function runJob(
  spec: JobSpec,
  titulo: string,
  onDone?: (outputs: string[]) => void,
  onFailed?: (error: SpErrorPayload) => void,
  retryOf?: string,
): Promise<string> {
  await ensureJobsListener();
  if (spec.inputs.some(isSession)) return applySession(spec, titulo, { onDone, onFailed, retryOf });
  if (!retryOf && useSession.getState().cursor) throw new Error("Incluye el PDF de la sesión para continuar.");
  const id = await submitJob(spec);
  useJobs.getState().register(id, titulo, onDone, { spec, onFailed, retryOf });
  return id;
}

/**
 * Reenvía una tarea terminada con otro motor (`options.engine_mode`); `"auto"` deja decidir al
 * registro. Devuelve el id de la tarea nueva, o `null` si no se conserva lo enviado (la
 * contraseña nunca se conserva: un PDF protegido hay que volver a lanzarlo).
 */
export async function retryWith(id: string, mode: EngineMode): Promise<string | null> {
  const job = useJobs.getState().jobs.find((j) => j.id === id);
  if (!job?.spec) return null;
  const spec: JobSpec = { ...job.spec, options: { ...job.spec.options, engine_mode: mode } };
  return runJob(spec, job.titulo, job.onDone, job.onFailed, id);
}

/**
 * «Reintentar» genérico: reenvía exactamente lo que se envió (incluido el motor fijado, si lo
 * había). Devuelve el id de la tarea nueva, o `null` si no se conserva lo enviado.
 */
export async function retry(id: string): Promise<string | null> {
  const job = useJobs.getState().jobs.find((j) => j.id === id);
  if (!job?.spec) return null;
  return runJob(job.spec, job.titulo, job.onDone, job.onFailed, id);
}

/**
 * Reenvía una tarea terminada con más opciones (p. ej. `ocr: true`). Devuelve el id de la tarea
 * nueva, o `null` si no se conserva lo enviado.
 */
export async function retryWithOptions(id: string, extra: Record<string, unknown>): Promise<string | null> {
  const job = useJobs.getState().jobs.find((j) => j.id === id);
  if (!job?.spec) return null;
  const spec: JobSpec = { ...job.spec, options: { ...job.spec.options, ...extra } };
  return runJob(spec, job.titulo, job.onDone, job.onFailed, id);
}
