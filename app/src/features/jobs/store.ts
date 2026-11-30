import { create } from "zustand";
import type { JobEvent, JobSpec, SpErrorPayload } from "../../ipc/types";

export type JobEstado = "en-cola" | "en-curso" | "hecho" | "error" | "cancelado";

export interface JobView {
  id: string;
  titulo: string;
  estado: JobEstado;
  fraction: number;
  stage: string;
  outputs: string[];
  engine: string | null;
  /** Motores usados (sin repetir, en orden); con varias entradas pueden ser varios. */
  engines: string[];
  /** Avisos al usuario del resultado (omitidos de un ZIP, soporte parcial…). */
  notices: string[];
  error: SpErrorPayload | null;
  /** Lo que se envió, para poder reintentar. Nunca contiene la contraseña. */
  spec: JobSpec | null;
  /** La tarea se envió con contraseña (la contraseña en sí no se guarda). */
  usedPassword?: boolean;
  /** Se invoca una vez al terminar con éxito (p. ej. abrir el PDF resultante). */
  onDone?: (outputs: string[]) => void;
  /** Se invoca una vez si la tarea falla (p. ej. pedir la contraseña de un PDF). */
  onFailed?: (error: SpErrorPayload) => void;
  /** Id de la tarea de la que esta es un reintento (para seguir la cadena de reintentos). */
  retryOf?: string;
}

/** Callbacks y datos opcionales al registrar una tarea. */
export interface JobExtras {
  spec?: JobSpec;
  onFailed?: (error: SpErrorPayload) => void;
  retryOf?: string;
}

/** Copia del spec sin secretos: la contraseña solo vive el tiempo de enviar la tarea. */
export function scrubSpec(spec: JobSpec): JobSpec {
  if (!hasSecret(spec)) return spec;
  const options = { ...spec.options };
  delete options.password;
  delete options.passwords;
  delete options.new_password;
  delete options.pfx_password;
  return { ...spec, options };
}

/**
 * La tarea lleva una contraseña (`password`), una por entrada (`passwords`, en «organize»), la
 * nueva de «proteger» (`new_password`) o la del certificado de la firma digital (`pfx_password`,
 * aunque esté vacía).
 */
function hasSecret(spec: JobSpec | undefined): boolean {
  return Boolean(spec?.options && ["password", "passwords", "new_password", "pfx_password"].some((k) => k in (spec.options ?? {})));
}

interface JobsState {
  jobs: JobView[];
  /** Da título a una tarea recién enviada (puede que sus eventos ya hayan llegado). */
  register: (id: string, titulo: string, onDone?: (outputs: string[]) => void, extras?: JobExtras) => void;
  apply: (e: JobEvent) => void;
  /** Quita las tareas terminadas (hechas, fallidas o canceladas). */
  clearFinished: () => void;
  reset: () => void;
}

const FINAL: JobEstado[] = ["hecho", "error", "cancelado"];

function blank(id: string, titulo = "Tarea"): JobView {
  return {
    id,
    titulo,
    estado: "en-cola",
    fraction: 0,
    stage: "",
    outputs: [],
    engine: null,
    engines: [],
    notices: [],
    error: null,
    spec: null,
  };
}

/** Motores con nombre en español; cualquier otro id se muestra tal cual. */
export function engineLabel(id: string | null): string | null {
  if (!id) return null;
  const names: Record<string, string> = {
    digital_sign: "Firma con certificado",
    image: "Motor de imágenes",
    libre_office: "LibreOffice",
    ms_office: "Microsoft Office",
    qpdf: "qpdf",
    reflow: "Motor de Seraphin",
    tesseract: "OCR",
    web_view: "Navegador integrado",
  };
  return names[id] ?? id;
}

export const useJobs = create<JobsState>((set) => {
  /** Aplica `change` a la tarea `id`, creándola si no existe (el evento puede ir antes que `register`). */
  const upsert = (id: string, change: (j: JobView) => JobView) =>
    set((s) => {
      const found = s.jobs.some((j) => j.id === id);
      return { jobs: found ? s.jobs.map((j) => (j.id === id ? change(j) : j)) : [change(blank(id)), ...s.jobs] };
    });

  return {
    jobs: [],

    register(id, titulo, onDone, extras) {
      let late: JobView | undefined;
      const spec = extras?.spec ? scrubSpec(extras.spec) : null;
      const usedPassword = hasSecret(extras?.spec);
      const onFailed = extras?.onFailed;
      const retryOf = extras?.retryOf;
      set((s) => {
        const found = s.jobs.find((j) => j.id === id);
        const known = { titulo, onDone, onFailed, spec, retryOf, usedPassword };
        if (!found) return { jobs: [{ ...blank(id), ...known }, ...s.jobs] };
        if (found.estado === "hecho" || found.estado === "error") late = found;
        return { jobs: s.jobs.map((j) => (j.id === id ? { ...j, ...known } : j)) };
      });
      // El evento final llegó antes de registrar: ejecutar ya el callback.
      if (late?.estado === "hecho" && onDone) onDone(late.outputs);
      if (late?.estado === "error" && late.error && onFailed) onFailed(late.error);
    },

    apply(e) {
      if (e.kind === "done") {
        let cb: JobView["onDone"];
        upsert(e.id, (j) => {
          if (j.estado === "hecho") return j;
          cb = j.onDone;
          const engines = e.outcome.engines ?? (e.outcome.engine ? [e.outcome.engine] : []);
          return {
            ...j,
            estado: "hecho",
            fraction: 1,
            outputs: e.outcome.outputs,
            engine: e.outcome.engine,
            engines,
            notices: e.outcome.notices ?? [],
          };
        });
        cb?.(e.outcome.outputs);
        return;
      }
      if (e.kind === "failed") {
        let notify: JobView["onFailed"];
        upsert(e.id, (j) => {
          if (FINAL.includes(j.estado)) return j;
          notify = j.onFailed;
          return { ...j, estado: "error", error: e.error };
        });
        notify?.(e.error);
        return;
      }
      upsert(e.id, (j) => {
        if (FINAL.includes(j.estado)) return j;
        switch (e.kind) {
          case "queued":
            return j;
          case "progress":
            return { ...j, estado: "en-curso", fraction: e.fraction, stage: e.stage };
          case "cancelled":
            return { ...j, estado: "cancelado" };
        }
      });
    },

    clearFinished() {
      set((s) => ({ jobs: s.jobs.filter((j) => !FINAL.includes(j.estado)) }));
    },

    reset() {
      set({ jobs: [] });
    },
  };
});
