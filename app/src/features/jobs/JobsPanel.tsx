import { Ban, CheckCircle2, CircleAlert, Loader2 } from "lucide-react";
import { cancelJob, openPath, revealInFolder } from "../../ipc/client";
import { Button } from "../../ui/Button";
import { fileName, useNav } from "../home/nav";
import { useViewer } from "../viewer/store";
import { retry, retryWith } from "./run";
import { engineLabel, useJobs, type JobView } from "./store";

const ESTADO: Record<JobView["estado"], string> = {
  "en-cola": "En cola",
  "en-curso": "En curso",
  hecho: "Listo",
  error: "No se pudo completar",
  cancelado: "Cancelada",
};

function StateIcon({ estado }: { estado: JobView["estado"] }) {
  const cls = "shrink-0";
  if (estado === "hecho") return <CheckCircle2 size={14} className={`${cls} text-brand-cream`} aria-hidden="true" />;
  if (estado === "error") return <CircleAlert size={14} className={`${cls} text-app-danger`} aria-hidden="true" />;
  if (estado === "cancelado") return <Ban size={14} className={`${cls} text-app-muted`} aria-hidden="true" />;
  return <Loader2 size={14} className={`${cls} animate-spin text-brand-cream-lo`} aria-hidden="true" />;
}

function isPdf(path: string): boolean {
  return path.toLowerCase().endsWith(".pdf");
}

/**
 * Fallo atribuible a Microsoft Office: lo dice el motor, o se pidió Office y el registro lo rechazó
 * (sin licencia). Una contraseña no es culpa del motor: LibreOffice tampoco abriría el archivo.
 */
function officeFailure(job: JobView): boolean {
  if (job.estado !== "error" || !job.spec || job.error?.code === "password") return false;
  if (job.error?.engine === "ms_office") return true;
  const opts = job.spec.options as { engine_mode?: unknown } | undefined;
  return job.error?.code === "engine_unavailable" && opts?.engine_mode === "ms_office";
}

/** Formato de destino de la tarea (`options.to`); sin él se trata como PDF, el caso histórico. */
function targetOf(job: JobView): string {
  const to = (job.spec?.options as { to?: unknown } | undefined)?.to;
  return typeof to === "string" ? to.toLowerCase() : "pdf";
}

function Job({ job }: { job: JobView }) {
  const setNotice = useNav((s) => s.setNotice);
  const go = useNav((s) => s.go);
  const openInViewer = useViewer((s) => s.openPath);
  const running = job.estado === "en-cola" || job.estado === "en-curso";
  const first = job.outputs[0];
  const engineIds = job.engines.length > 0 ? job.engines : job.engine ? [job.engine] : [];
  const engines = engineIds.map((e) => engineLabel(e) ?? e).join(", ");
  const officeFailed = officeFailure(job);
  const officeUnavailable = officeFailed && job.error?.code === "engine_unavailable";
  // LibreOffice solo convierte hacia PDF; PDF→Word lo hace también el motor propio de Seraphin.
  const target = targetOf(job);
  const offerLibre = officeFailed && target === "pdf";
  // Word rechaza los PDF cifrados; el motor de Seraphin sí puede (pide la contraseña).
  const wordRefusedPdf = job.estado === "error" && job.spec !== null && job.error?.code === "password" && job.error.engine === "ms_office";
  const offerSeraphin = (officeFailed || wordRefusedPdf) && target === "docx";
  const pct = Math.round(job.fraction * 100);
  const userDetail = job.error?.user_detail === true ? job.error.detail : null;
  // En `unsupported` el mensaje general habla del formato y no del motivo: solo el motivo.
  const onlyDetail = job.error?.code === "unsupported" && Boolean(userDetail);

  const fail = (e: unknown) => setNotice(e instanceof Error ? e.message : "No se pudo completar la acción.");

  const open = () => {
    if (!first) return;
    if (isPdf(first)) {
      go("viewer", () => void openInViewer(first));
    } else {
      openPath(first).catch(fail);
    }
  };

  return (
    <li className="rounded-lg border border-app-line bg-app-card p-2.5" aria-label={job.titulo}>
      <div className="flex items-center gap-2">
        <StateIcon estado={job.estado} />
        <span className="min-w-0 flex-1 truncate text-sm font-semibold text-app-text">{job.titulo}</span>
        <span className="shrink-0 text-[10px] uppercase tracking-[0.12em] text-app-muted">{ESTADO[job.estado]}</span>
      </div>

      {running && (
        <div className="mt-2">
          <div
            role="progressbar"
            aria-label={`Progreso de ${job.titulo}`}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={pct}
            className="h-1.5 overflow-hidden rounded-full bg-app-line"
          >
            <div className="h-full rounded-full bg-brand-wine transition-[width]" style={{ width: `${pct}%` }} />
          </div>
          <p className="mt-1 text-xs text-app-muted">{job.stage || "Esperando turno…"}</p>
        </div>
      )}

      {job.estado === "error" && (
        <p role="alert" className="mt-1.5 break-words text-xs text-app-danger">
          {onlyDetail ? userDetail : (job.error?.message ?? "No se pudo completar la tarea.")}
        </p>
      )}
      {job.estado === "error" && userDetail && !onlyDetail && <p className="mt-0.5 break-words text-xs text-app-muted">{userDetail}</p>}
      {officeUnavailable && (offerLibre || offerSeraphin) && (
        <p className="mt-1 text-xs text-app-muted">
          Microsoft Office no tiene una licencia activa. Puedes convertir con {offerLibre ? "LibreOffice" : "el motor de Seraphin"}.
        </p>
      )}

      {job.estado === "hecho" && first && (
        <p className="mt-1.5 truncate text-xs text-app-muted" title={first}>
          {job.outputs.length > 1 ? `${job.outputs.length} archivos · ` : ""}
          {fileName(first)}
        </p>
      )}
      {engines && job.estado === "hecho" && (
        <p className="text-[10px] text-app-muted">
          {job.spec?.tool === "organize" || job.spec?.tool === "docops" ? "Hecho" : "Convertido"} con {engines}
        </p>
      )}

      {job.estado === "hecho" &&
        job.notices.map((n) => (
          <p key={n} role="status" className="mt-1 break-words text-xs leading-relaxed text-brand-cream-lo">
            {n}
          </p>
        ))}

      <div className="mt-2 flex flex-wrap gap-1.5">
        {job.estado === "hecho" && first && (
          <>
            <Button size="sm" variant="primary" onClick={open}>
              Abrir
            </Button>
            <Button size="sm" onClick={() => revealInFolder(first).catch(fail)}>
              Mostrar en carpeta
            </Button>
          </>
        )}
        {running && (
          <Button size="sm" onClick={() => cancelJob(job.id).catch(fail)}>
            Cancelar
          </Button>
        )}
        {offerLibre && (
          <Button size="sm" variant="primary" onClick={() => void retryWith(job.id, "libre_office").catch(fail)}>
            Reintentar con LibreOffice
          </Button>
        )}
        {offerSeraphin && (
          <Button size="sm" variant="primary" onClick={() => void retryWith(job.id, "auto").catch(fail)}>
            Reintentar con el motor de Seraphin
          </Button>
        )}
        {job.estado === "error" && job.spec && job.error?.code !== "password" && !job.usedPassword && (
          <Button size="sm" onClick={() => void retry(job.id).catch(fail)}>
            Reintentar
          </Button>
        )}
      </div>
    </li>
  );
}

export function JobsPanel() {
  const jobs = useJobs((s) => s.jobs);
  const clearFinished = useJobs((s) => s.clearFinished);
  const hasFinished = jobs.some((j) => j.estado === "hecho" || j.estado === "error" || j.estado === "cancelado");
  return (
    <aside
      id="jobs-panel"
      aria-label="Tareas"
      className="flex w-80 shrink-0 flex-col border-l border-app-line bg-app-panel"
    >
      <div className="flex items-center justify-between border-b border-app-line px-3 py-2">
        <h2 className="text-[11px] font-bold uppercase tracking-[0.14em] text-brand-cream-lo">Tareas</h2>
        {hasFinished && (
          <Button size="sm" onClick={clearFinished}>
            Limpiar terminadas
          </Button>
        )}
      </div>
      {jobs.length === 0 ? (
        <p className="p-3 text-sm text-app-muted">Aquí verás el progreso de tus conversiones.</p>
      ) : (
        <ul className="scroll-thin flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-2.5">
          {jobs.map((j) => (
            <Job key={j.id} job={j} />
          ))}
        </ul>
      )}
    </aside>
  );
}
