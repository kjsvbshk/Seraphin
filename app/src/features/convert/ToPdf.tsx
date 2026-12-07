import { FileText, Trash2, Upload } from "lucide-react";
import { useState } from "react";
import { pickFiles } from "../../ipc/native";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { FOCUS_RING } from "../../ui/focus";
import { useCapabilities } from "../capabilities/store";
import { fileName, useNav } from "../home/nav";
import { runJob } from "../jobs/run";
import { useViewer } from "../viewer/store";
import { docExtensions, docSources } from "./formats";
import { convertOptions } from "./settings";
import { useToPdf } from "./store";
import { ToolWorkspace, WorkspaceAction, WorkspacePane, WorkspaceStatus } from "../workspace/Workspace";

export function ToPdf() {
  const items = useToPdf((s) => s.items);
  const add = useToPdf((s) => s.add);
  const remove = useToPdf((s) => s.remove);
  const clear = useToPdf((s) => s.clear);
  const caps = useCapabilities((s) => s.caps);
  const go = useNav((s) => s.go);
  const setNotice = useNav((s) => s.setNotice);
  const [busy, setBusy] = useState(false);

  const noEngine = caps !== null && docSources(caps).length === 0;

  const addFromDialog = async () => {
    try {
      add(
        await pickFiles({
          title: "Añadir archivos",
          filterName: "Documentos",
          extensions: docExtensions(caps),
        }),
      );
    } catch {
      setNotice("No se pudo abrir el selector de archivos.");
    }
  };

  const convert = async () => {
    setBusy(true);
    const batch = items.filter((i) => i.format !== null);
    let failed = 0;
    // Una tarea por archivo: cada uno tiene su progreso, su motor, sus avisos y su reintento.
    for (const item of batch) {
      try {
        await runJob(
          { tool: "convert", inputs: [item.path], options: convertOptions(), output: "next_to_input" },
          fileName(item.path),
          (outputs) => {
            // Solo si el usuario sigue en esta pantalla: no se le arranca de lo que esté haciendo.
            if (
              useNav.getState().screen === "to-pdf" &&
              batch.length === 1 &&
              outputs.length === 1 &&
              outputs[0].toLowerCase().endsWith(".pdf")
            ) {
              useNav.getState().go("viewer", () => void useViewer.getState().openPath(outputs[0]));
            }
          },
        );
        remove(item.path);
      } catch (e) {
        failed += 1;
        if (failed === 1) setNotice(e instanceof Error ? e.message : "No se pudo iniciar la tarea.");
      }
    }
    if (failed > 1) setNotice(`No se pudieron iniciar ${failed} tareas.`);
    if (failed < batch.length) useNav.getState().openJobs();
    setBusy(false);
  };

  const convertible = items.filter((i) => i.format !== null).length;

  return (
    <ToolWorkspace title="Convertir a" accent="PDF" intro="Documentos, hojas de cálculo, presentaciones y páginas web, guardados como PDF. Tus originales no se modifican." paged={false}>

        <WorkspacePane>
        <section
          aria-label="Zona para soltar archivos"
          className="rounded-xl border-2 border-dashed border-app-line bg-app-panel px-6 py-8 text-center"
        >
          <Upload size={24} className="mx-auto mb-2 text-brand-cream-lo" aria-hidden="true" />
          <p className="text-sm text-app-muted">
            Suelta aquí documentos, hojas de cálculo, presentaciones, páginas web o ZIP.
          </p>
          <div className="mt-3 flex justify-center">
            <Button variant="primary" disabled={noEngine} onClick={() => void addFromDialog()}>
              Añadir archivos
            </Button>
          </div>
          {noEngine && (
            <p role="status" className="mt-3 text-xs text-app-muted">
              Ningún motor puede convertir a PDF ahora mismo.{" "}
              <button
                type="button"
                className={`font-semibold text-brand-cream underline ${FOCUS_RING}`}
                onClick={() => go("settings")}
              >
                Revisa Ajustes
              </button>
              .
            </p>
          )}
        </section>

        <Card title="Archivos">
          {items.length === 0 ? (
            <p className="text-sm text-app-muted">Todavía no hay archivos. Añádelos o suéltalos en la ventana.</p>
          ) : (
            <ul className="flex flex-col gap-2" aria-label="Archivos por convertir">
              {items.map((item) => (
                <li
                  key={item.path}
                  className="flex items-center gap-3 rounded-md border border-app-line bg-app-card p-2"
                >
                  <FileText size={16} className="shrink-0 text-brand-cream-lo" aria-hidden="true" />
                  <span className="min-w-0 flex-1 truncate text-sm" title={item.path}>
                    {fileName(item.path)}
                  </span>
                  {item.format ? (
                    <span className="shrink-0 rounded-full border border-app-line px-2 py-0.5 text-[10px] uppercase tracking-[0.12em] text-app-muted">
                      {item.format}
                    </span>
                  ) : (
                    <span role="alert" className="shrink-0 text-xs text-app-danger">
                      Formato no admitido
                    </span>
                  )}
                  <Button
                    size="sm"
                    aria-label={`Quitar ${fileName(item.path)}`}
                    title="Quitar"
                    onClick={() => remove(item.path)}
                  >
                    <Trash2 size={14} aria-hidden="true" />
                  </Button>
                </li>
              ))}
            </ul>
          )}
          {items.length > 0 && (
            <div className="mt-3">
              <Button onClick={clear}>Vaciar lista</Button>
            </div>
          )}
        </Card>
        </WorkspacePane>

        <WorkspaceAction>
          <Button variant="primary" disabled={convertible === 0 || busy} onClick={() => void convert()}>
            {busy ? "Enviando…" : "Convertir"}
          </Button>
        </WorkspaceAction>
        <WorkspaceStatus>
          <p className="text-xs text-app-muted">{items.length ? "El resultado aparece en Tareas." : "Añade archivos o suéltalos en la ventana."}</p>
        </WorkspaceStatus>
    </ToolWorkspace>
  );
}
