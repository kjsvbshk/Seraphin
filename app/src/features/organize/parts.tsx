/** Piezas comunes de las pantallas de Organizar y de seguridad y ajustes. */

import { CheckCircle2, CircleAlert } from "lucide-react";
import { useEffect, useId, useState, type ReactNode } from "react";
import { openPath, revealInFolder } from "../../ipc/client";
import { pickFolder, pickPdfs } from "../../ipc/native";
import type { JobSpec, OrganizeOperation } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { engineReady, useCapabilities } from "../capabilities/store";
import { fileName, useNav } from "../home/nav";
import { Progress } from "../jobs/Progress";
import { runJob } from "../jobs/run";
import type { JobView } from "../jobs/store";
import { useLatestJob } from "../jobs/useLatestJob";
import { errorText } from "../ocr/store";
import { PasswordPrompt } from "../viewer/PasswordPrompt";
import { pathKey, useViewer } from "../viewer/store";
import { buildSpec, type OrganizeInput } from "./operation";
import { acceptsMany, useOrganize, type ListId, type PdfItem } from "./store";

const UNAVAILABLE = "Organizar PDF no está disponible en este equipo.";
export const NOOP = "Así daría el mismo documento: no hay nada que hacer.";

/** Los PDF de una lista; mientras la pantalla está montada se mantienen abiertos los que lo necesiten. */
export function useOrganizeList(list: ListId): PdfItem[] {
  useEffect(() => {
    useOrganize.getState().activate(list);
    return () => useOrganize.getState().release(list);
  }, [list]);
  return useOrganize((s) => s.lists[list]);
}

/** Añade y, si la lista admite varios, devuelve el aviso de los que ya estaban. */
export function addToList(list: ListId, paths: string[]): string | null {
  const repeated = useOrganize.getState().add(list, paths);
  if (!repeated || !acceptsMany(list)) return null;
  return repeated === 1 ? "Ese PDF ya está en la lista." : `${repeated} PDF ya estaban en la lista.`;
}

/** `addToList` mostrando el aviso. */
export function addPdfs(list: ListId, paths: string[]): void {
  const notice = addToList(list, paths);
  if (notice) useNav.getState().setNotice(notice);
}

export async function addFromDialog(list: ListId, multiple: boolean): Promise<void> {
  try {
    const paths = await pickPdfs(multiple);
    if (paths.length) addPdfs(list, paths);
  } catch {
    useNav.getState().setNotice("No se pudo abrir el selector de archivos.");
  }
}

/** Estado de un archivo en pocas palabras. */
export function itemStatus(item: PdfItem): string {
  switch (item.status) {
    case "loading":
      return "Abriendo…";
    case "password":
      return "Necesita contraseña";
    case "error":
      return item.error ?? "No se pudo abrir el archivo.";
    case "ready":
      return item.pageCount === 1 ? "1 página" : `${item.pageCount ?? 0} páginas`;
  }
}

/** Lo que impide usar los archivos de una lista; `null` si todos están abiertos. */
export function blockedFiles(items: PdfItem[]): string | null {
  if (items.some((i) => i.status === "loading")) return "Espera a que se abran los archivos.";
  if (items.some((i) => i.status === "password")) return "Escribe la contraseña o quita el archivo protegido.";
  if (items.some((i) => i.status === "error")) return "Quita los archivos que no se pueden abrir.";
  return null;
}

/** Petición de contraseña del primer archivo de la lista que la necesite. */
export function PasswordGate({ list, items }: { list: ListId; items: PdfItem[] }) {
  const item = items.find((i) => i.status === "password");
  if (!item) return null;
  return (
    <PasswordPrompt
      key={item.id}
      name={fileName(item.path)}
      error={item.error}
      onSubmit={(pw) => useOrganize.getState().submitPassword(list, item.id, pw)}
      onCancel={() => useOrganize.getState().remove(list, item.id)}
    />
  );
}

export function SingleFileCard({
  list,
  item,
  guard = (action) => action(),
}: {
  list: ListId;
  item: PdfItem | undefined;
  /** Envuelve cambiar o quitar el PDF. */
  guard?: (action: () => void) => void;
}) {
  // Primero se elige: cancelar el selector o elegir el mismo no cambia (ni pierde) nada.
  const choose = async () => {
    try {
      const [path] = await pickPdfs(false);
      if (path && !(item && pathKey(path) === pathKey(item.path))) guard(() => addPdfs(list, [path]));
    } catch {
      useNav.getState().setNotice("No se pudo abrir el selector de archivos.");
    }
  };
  return (
    <Card title="Archivo">
      <div className="flex items-center justify-between gap-3">
        <span className="min-w-0 truncate text-sm" title={item?.path}>
          {item ? fileName(item.path) : <span className="text-app-muted">Suelta un PDF en la ventana o elígelo.</span>}
        </span>
        <div className="flex shrink-0 gap-2">
          <Button onClick={() => void choose()}>Elegir PDF</Button>
          {item && <Button onClick={() => guard(() => useOrganize.getState().remove(list, item.id))}>Quitar</Button>}
        </div>
      </div>
      {item && item.status !== "error" && <p className="mt-2 text-xs text-app-muted">{itemStatus(item)}</p>}
      {item?.status === "error" && (
        <p role="alert" className="mt-2 flex items-center gap-2 text-sm text-app-danger">
          <CircleAlert size={14} className="shrink-0" aria-hidden="true" />
          {itemStatus(item)}
        </p>
      )}
    </Card>
  );
}

export function OutputCard({
  folder,
  setFolder,
  beside = "Guardar junto al original",
}: {
  folder: string | null;
  setFolder: (f: string | null) => void;
  /** Dónde se guarda si no se elige carpeta. */
  beside?: string;
}) {
  const choose = async () => {
    try {
      const f = await pickFolder();
      if (f) setFolder(f);
    } catch {
      useNav.getState().setNotice("No se pudo abrir el selector de carpetas.");
    }
  };
  return (
    <Card title="Salida">
      <div className="flex items-center justify-between gap-3">
        <span className="min-w-0 truncate text-sm text-app-muted" title={folder ?? undefined}>
          {folder ? `Guardar en ${folder}` : beside}
        </span>
        <div className="flex shrink-0 gap-2">
          <Button size="sm" onClick={() => void choose()}>
            Elegir carpeta…
          </Button>
          {folder && (
            <Button size="sm" onClick={() => setFolder(null)}>
              Junto al original
            </Button>
          )}
        </div>
      </div>
    </Card>
  );
}

export interface TaskState {
  job: JobView | undefined;
  /** Enviando o en marcha: no se puede lanzar otra. */
  busy: boolean;
}

export interface OrganizeJob extends TaskState {
  submit: (op: OrganizeOperation, inputs: OrganizeInput[], folder: string | null, titulo: string) => Promise<void>;
}

/**
 * La tarea lanzada desde la pantalla. `version` resume lo que se envía: en cuanto cambia, el
 * resultado ya no es el de lo que se ve y deja de mostrarse (una tarea en marcha, al acabar).
 */
export function useTaskJob(version = "") {
  const [sent, setSent] = useState<{ id: string; version: string; stale: boolean } | null>(null);
  const [sending, setSending] = useState(false);
  const job = useLatestJob(sent?.id ?? null);
  // Ajuste durante el render: una vez desfasado no vuelve, aunque se deshaga el cambio.
  if (sent && !sent.stale && sent.version !== version) setSent({ ...sent, stale: true });

  const submit = async (spec: JobSpec, titulo: string): Promise<void> => {
    setSending(true);
    try {
      setSent({ id: await runJob(spec, titulo), version, stale: false });
      useNav.getState().openJobs();
    } catch (e) {
      useNav.getState().setNotice(errorText(e, "No se pudo iniciar la tarea."));
    } finally {
      setSending(false);
    }
  };

  const running = job?.estado === "en-cola" || job?.estado === "en-curso";
  return { job: sent?.stale && !running ? undefined : job, busy: sending || running, submit };
}

/** `useTaskJob` para las tareas de Organizar. */
export function useOrganizeJob(version = ""): OrganizeJob {
  const task = useTaskJob(version);
  return { ...task, submit: (op, inputs, folder, titulo) => task.submit(buildSpec(op, inputs, folder), titulo) };
}

function ResultCard({ job }: { job: JobView }) {
  const first = job.outputs[0];
  const fail = (e: unknown) => useNav.getState().setNotice(errorText(e, "No se pudo completar la acción."));
  const open = () => {
    if (!first) return;
    if (first.toLowerCase().endsWith(".pdf")) {
      useNav.getState().go("viewer", () => void useViewer.getState().openPath(first));
    } else {
      openPath(first).catch(fail);
    }
  };
  return (
    <Card title="Resultado">
      {(job.estado === "en-cola" || job.estado === "en-curso") && (
        <Progress job={job} verb="Procesando" label="Progreso de la tarea" />
      )}
      {job.estado === "hecho" && first && (
        <div className="flex flex-col gap-2">
          <p className="flex items-center gap-2 text-sm text-app-text">
            <CheckCircle2 size={14} className="shrink-0 text-brand-cream" aria-hidden="true" />
            <span className="min-w-0 truncate" title={first}>
              Listo · {fileName(first)}
            </span>
          </p>
          {job.notices.map((n) => (
            <p key={n} role="status" className="break-words text-xs leading-relaxed text-brand-cream-lo">
              {n}
            </p>
          ))}
          <div className="flex flex-wrap gap-2">
            <Button onClick={open}>Abrir</Button>
            <Button onClick={() => revealInFolder(first).catch(fail)}>Mostrar en carpeta</Button>
          </div>
        </div>
      )}
      {job.estado === "error" && (
        <p role="alert" className="flex items-start gap-2 break-words text-sm text-app-danger">
          <CircleAlert size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
          {job.error ? errorText(job.error, "No se pudo completar la tarea.") : "No se pudo completar la tarea."}
        </p>
      )}
      {job.estado === "cancelado" && <p className="text-sm text-app-muted">Tarea cancelada.</p>}
    </Card>
  );
}

/** Resultado de la última tarea y botón principal con el motivo cuando no se puede usar. */
export function Actions({
  label,
  reason,
  task,
  onRun,
  unavailable = UNAVAILABLE,
}: {
  label: string;
  /** Por qué no se puede lanzar todavía; `null` si se puede. */
  reason: string | null;
  task: TaskState;
  onRun: () => void;
  /** Qué se dice si falta qpdf. */
  unavailable?: string;
}) {
  const ready = engineReady(useCapabilities((s) => s.caps?.engines), "qpdf");
  const why = ready ? reason : unavailable;
  const whyId = useId();
  return (
    <>
      {task.job && <ResultCard job={task.job} />}
      <div className="flex items-center justify-end gap-3">
        {why && (
          <p id={whyId} className="text-xs text-app-muted">
            {why}
          </p>
        )}
        <Button
          variant="primary"
          aria-describedby={why ? whyId : undefined}
          disabled={why !== null || task.busy}
          onClick={onRun}
        >
          {label}
        </Button>
      </div>
    </>
  );
}

export function ScreenLayout({
  title,
  accent,
  intro,
  children,
}: {
  title: string;
  accent: string;
  intro: string;
  children: ReactNode;
}) {
  return (
    <div className="scroll-thin h-full overflow-y-auto p-6">
      <div className="mx-auto flex max-w-3xl flex-col gap-4">
        <h1 className="font-display text-2xl font-extrabold tracking-[-0.035em]">
          {title} <span className="font-serif font-medium italic text-brand-cream">{accent}</span>
        </h1>
        <p className="text-sm text-app-muted">{intro}</p>
        {children}
      </div>
    </div>
  );
}
