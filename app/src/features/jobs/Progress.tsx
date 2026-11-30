import { Loader2 } from "lucide-react";
import type { JobView } from "./store";

/** Progreso de una tarea en curso: etapa en texto y barra con rol `progressbar`. */
export function Progress({ job, verb = "Convirtiendo", label = "Progreso de la conversión" }: {
  job: JobView;
  verb?: string;
  label?: string;
}) {
  const pct = Math.round(job.fraction * 100);
  return (
    <div>
      <p role="status" className="flex items-center gap-2 text-sm text-app-text">
        <Loader2 size={14} className="shrink-0 animate-spin text-brand-cream-lo" aria-hidden="true" />
        {verb}… {job.stage}
      </p>
      <div
        role="progressbar"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct}
        className="mt-2 h-1.5 overflow-hidden rounded-full bg-app-line"
      >
        <div className="h-full rounded-full bg-brand-wine transition-[width]" style={{ width: `${pct}%` }} />
      </div>
    </div>
  );
}
