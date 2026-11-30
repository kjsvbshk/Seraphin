import { useJobs, type JobView } from "./store";

/**
 * La tarea más reciente de la cadena de reintentos que empieza en `jobId`, también si se
 * reintentó desde el panel de Tareas.
 */
export function useLatestJob(jobId: string | null): JobView | undefined {
  return useJobs((s) => {
    let cur = jobId ? s.jobs.find((j) => j.id === jobId) : undefined;
    for (let next = cur && s.jobs.find((j) => j.retryOf === cur?.id); next; next = s.jobs.find((j) => j.retryOf === cur?.id)) {
      cur = next;
    }
    return cur;
  });
}
