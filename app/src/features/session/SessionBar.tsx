import { useEffect, useRef, useState } from "react";
import { ArrowLeft, ArrowRight, Check, X } from "lucide-react";
import {
  cancelJob, closeDiscardingChanges, onCloseRequested, revealInFolder,
  sessionFinalize, setUnsavedChanges,
} from "../../ipc/client";
import { pickFolder } from "../../ipc/native";
import { Button } from "../../ui/Button";
import { isDirty, useEditor } from "../editor/store";
import { ensureJobsListener } from "../jobs/run";
import { useJobs } from "../jobs/store";
import { changeTool, endSession, exportsCopy, historyStep, report, track, useSession, type Tool } from "./store";

const groups: [string, [Tool, string][]][] = [
  ["Modificar el documento", [
    ["edit", "Editar PDF"], ["organize", "Organizar páginas"], ["merge", "Unir PDF"],
    ["rotate", "Rotar"], ["delete-pages", "Borrar páginas"], ["extract-pages", "Conservar páginas"],
    ["crop", "Recortar"], ["ocr-pdf", "Reconocer texto (OCR)"], ["annotate", "Anotar"],
    ["forms", "Rellenar formularios"], ["sign", "Firma visual"], ["watermark", "Marca de agua"],
    ["page-numbers", "Numerar páginas"], ["flatten", "Aplanar"], ["compress", "Comprimir"],
  ]],
  ["Exportar una copia independiente", [
    ["protect", "Proteger con contraseña"], ["redact", "Redactar"], ["digital-sign", "Firmar con certificado"],
    ["pdf-to-pdfa", "PDF/A"], ["split", "Dividir"], ["from-pdf", "Word, Excel o PowerPoint"],
    ["pdf-to-images", "Imágenes"],
  ]],
];

export function SessionBar() {
  const { cursor, tool, waiting, jobId, output, message, error, redactedCopy } = useSession();
  const dirty = useEditor(isDirty);
  const job = useJobs((s) => s.jobs.find((j) => j.id === jobId));
  const [closing, setClosing] = useState<"window" | "document" | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    if (!cursor) return;
    let gone = false;
    let off: (() => void) | undefined;
    const acknowledge = () => void setUnsavedChanges(true).catch(report);
    onCloseRequested(() => {
      acknowledge();
      setClosing("window");
    }).then((dispose) => {
      if (gone) dispose();
      else { off = dispose; acknowledge(); }
    }).catch(report);
    return () => {
      gone = true;
      off?.();
      void setUnsavedChanges(false).catch(() => undefined);
    };
  }, [cursor?.session]);

  useEffect(() => {
    if (closing) dialog.current?.showModal();
    else dialog.current?.close();
  }, [closing]);

  if (!cursor) return null;
  const finish = async () => {
    try {
      const folder = await pickFolder();
      if (!folder) return;
      await ensureJobsListener();
      await track(cursor, "Finalizar documento", () => sessionFinalize(cursor, folder));
    } catch (e) {
      report(e);
    }
  };

  const discard = async () => {
    const quit = closing === "window";
    setClosing(null);
    if (await endSession(true) && quit) await closeDiscardingChanges().catch(report);
  };
  return (
    <section aria-label="Sesión de documento" className="border-b border-app-line bg-app-panel px-4 py-2">
      <div className="flex flex-wrap items-center gap-2">
        <span title={cursor.name} className="min-w-24 flex-1 truncate text-sm font-semibold">{cursor.name}</span>
        <select
          aria-label="Cambiar herramienta"
          className="max-w-56 rounded-md border border-app-line bg-app-card px-2 py-1.5 text-sm text-app-text focus-visible:outline-brand-cream"
          disabled={waiting}
          value={tool}
          onChange={(event) => changeTool(event.target.value as Tool)}
        >
          {groups.map(([group, choices]) => (
            <optgroup key={group} label={group}>
              {choices.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
            </optgroup>
          ))}
        </select>
        <Button size="sm" disabled={waiting || dirty || !cursor.can_undo} onClick={() => void historyStep("undo")}>
          <ArrowLeft size={14} aria-hidden="true" /> Deshacer paso
        </Button>
        <Button size="sm" disabled={waiting || dirty || !cursor.can_redo} onClick={() => void historyStep("redo")}>
          <ArrowRight size={14} aria-hidden="true" /> Rehacer paso
        </Button>
        {waiting ? (
          <Button size="sm" disabled={!jobId} onClick={() => jobId && void cancelJob(jobId).catch(report)}>Cancelar tarea</Button>
        ) : (
          <Button variant="primary" size="sm" disabled={dirty || tool !== "edit"} title={tool === "edit" ? "Guardar la versión actual" : "Vuelve a Editar PDF para finalizar la sesión"} onClick={() => void finish()}>
            <Check size={14} aria-hidden="true" /> Finalizar
          </Button>
        )}
        <Button size="sm" aria-label="Cerrar sesión" disabled={waiting} onClick={() => setClosing("document")}>
          <X size={15} aria-hidden="true" />
        </Button>
      </div>
      <div className="mt-1 flex items-center gap-2 text-xs text-app-muted">
        {error && <span role="alert" className="text-app-danger">{error}</span>}
        {!error && <span role="status" className="max-h-16 overflow-y-auto">
          {waiting ? `Procesando… ${Math.round((job?.fraction ?? 0) * 100)} %`
            : dirty ? `${output ? `${message} ` : ""}Aplica los cambios pendientes antes de finalizar o cambiar de herramienta.`
            : message || (exportsCopy(tool)
              ? "Exporta una copia independiente. Vuelve a Editar PDF para finalizar la sesión."
              : tool === "edit" ? "Elige otra herramienta o finaliza para guardar el PDF."
              : "Aplica el cambio para volver al editor. Si cambias de herramienta se pierden las opciones sin aplicar.")}
        </span>}
        {output && <Button size="sm" onClick={() => void revealInFolder(output).catch(report)}>Mostrar en carpeta</Button>}
      </div>
      {redactedCopy && (
        <p className="mt-1 text-xs text-brand-cream">
          La copia redactada es un archivo aparte. Finalizar guarda este documento sin esa redacción, con los datos visibles.
        </p>
      )}
      <dialog ref={dialog} onCancel={() => setClosing(null)} aria-labelledby="session-close-title"
        onKeyDown={(e) => e.stopPropagation()}
        className="m-auto max-w-md rounded-lg border border-app-line bg-app-panel p-5 text-app-text backdrop:bg-app-bg/80">
        <h2 id="session-close-title" className="font-display text-xl font-bold">Cerrar sesión</h2>
        <p className="my-4 text-sm">
          {waiting ? "Espera a que termine la tarea o cancélala antes de cerrar."
            : "Se borrarán el historial y los cambios sin guardar. Las copias que ya guardaste se conservarán."}
        </p>
        <div className="flex justify-end gap-2">
          <Button onClick={() => setClosing(null)}>Seguir trabajando</Button>
          <Button disabled={waiting} onClick={() => void discard()}>Cerrar y descartar</Button>
        </div>
      </dialog>
    </section>
  );
}
