import { ArrowDown, ArrowUp, ImageOff, Trash2 } from "lucide-react";
import { useState } from "react";
import type { OutputTarget } from "../../ipc/types";
import { pickFiles, pickFolder } from "../../ipc/native";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Segmented } from "../../ui/Segmented";
import { Switch } from "../../ui/Switch";
import { imageExtensions, useCapabilities } from "../capabilities/store";
import { fileName, useNav } from "../home/nav";
import { runJob } from "../jobs/run";
import { useViewer } from "../viewer/store";
import { useImages, type ImageItem } from "./store";
import { ToolWorkspace, WorkspaceAction, WorkspacePane, WorkspaceStatus } from "../workspace/Workspace";

function Thumb({ item }: { item: ImageItem }) {
  if (item.thumb && item.thumb !== "none") {
    return <img src={item.thumb} alt="" className="h-14 w-14 shrink-0 rounded border border-app-line object-cover" />;
  }
  return (
    <div
      className="flex h-14 w-14 shrink-0 items-center justify-center rounded border border-app-line bg-app-card text-app-muted"
      aria-hidden="true"
    >
      {item.thumb === "none" ? <ImageOff size={18} /> : <span className="text-[9px]">…</span>}
    </div>
  );
}

export function ImagesToPdf() {
  const items = useImages((s) => s.items);
  const add = useImages((s) => s.add);
  const remove = useImages((s) => s.remove);
  const move = useImages((s) => s.move);
  const clear = useImages((s) => s.clear);
  const setNotice = useNav((s) => s.setNotice);
  const caps = useCapabilities((s) => s.caps);
  const [page, setPage] = useState<"a4" | "auto">("a4");
  const [margin, setMargin] = useState<"small" | "none">("small");
  const [merge, setMerge] = useState(true);
  const [folder, setFolder] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const addFromDialog = async () => {
    try {
      add(
        await pickFiles({
          title: "Añadir imágenes",
          filterName: "Imágenes",
          extensions: imageExtensions(caps),
        }),
      );
    } catch {
      setNotice("No se pudo abrir el selector de archivos.");
    }
  };

  const chooseFolder = async () => {
    try {
      const f = await pickFolder();
      if (f) setFolder(f);
    } catch {
      setNotice("No se pudo abrir el selector de carpetas.");
    }
  };

  const create = async () => {
    setBusy(true);
    const output: OutputTarget = folder ? { folder } : "next_to_input";
    try {
      await runJob(
        {
          tool: "convert",
          inputs: items.map((i) => i.path),
          options: { to: "pdf", page, margin, orientation: "auto", merge },
          output,
        },
        merge || items.length === 1 ? "Imágenes a PDF" : `Imágenes a PDF (${items.length})`,
        (outputs) => {
          // Un único PDF: se abre en una pestaña junto al original.
          if (outputs.length === 1 && outputs[0].toLowerCase().endsWith(".pdf")) {
            useNav.getState().go("viewer", () => void useViewer.getState().openPath(outputs[0]));
          }
        },
      );
      useNav.getState().openJobs();
    } catch (e) {
      setNotice(e instanceof Error ? e.message : "No se pudo iniciar la tarea.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <ToolWorkspace title="Imágenes a" accent="PDF" intro="Junta fotos e imágenes en un PDF, en el orden de la lista." paged={false}>

        <WorkspacePane>
        <Card title="Imágenes">
          {items.length === 0 ? (
            <p className="text-sm text-app-muted">Suelta imágenes en la ventana o añádelas con el botón.</p>
          ) : (
            <ol className="flex flex-col gap-2" aria-label="Imágenes, en el orden del PDF">
              {items.map((item, i) => (
                <li
                  key={item.path}
                  className="flex items-center gap-3 rounded-md border border-app-line bg-app-card p-2"
                >
                  <Thumb item={item} />
                  <span className="w-5 shrink-0 text-center text-xs tabular-nums text-app-muted">{i + 1}</span>
                  <span className="min-w-0 flex-1 truncate text-sm" title={item.path}>
                    {fileName(item.path)}
                  </span>
                  <div className="flex shrink-0 gap-1">
                    <Button
                      size="sm"
                      aria-label={`Subir ${fileName(item.path)}`}
                      title="Subir"
                      disabled={i === 0}
                      onClick={() => move(item.path, -1)}
                    >
                      <ArrowUp size={14} aria-hidden="true" />
                    </Button>
                    <Button
                      size="sm"
                      aria-label={`Bajar ${fileName(item.path)}`}
                      title="Bajar"
                      disabled={i === items.length - 1}
                      onClick={() => move(item.path, 1)}
                    >
                      <ArrowDown size={14} aria-hidden="true" />
                    </Button>
                    <Button
                      size="sm"
                      aria-label={`Quitar ${fileName(item.path)}`}
                      title="Quitar"
                      onClick={() => remove(item.path)}
                    >
                      <Trash2 size={14} aria-hidden="true" />
                    </Button>
                  </div>
                </li>
              ))}
            </ol>
          )}
          <div className="mt-3 flex gap-2">
            <Button onClick={() => void addFromDialog()}>Añadir imágenes</Button>
            {items.length > 0 && <Button onClick={clear}>Vaciar lista</Button>}
          </div>
        </Card>
        </WorkspacePane>

        <Card title="Opciones">
          <div className="grid gap-4">
            <div>
              <p className="mb-1.5 text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">
                Tamaño de página
              </p>
              <Segmented
                label="Tamaño de página"
                value={page}
                onChange={setPage}
                options={[
                  { value: "a4", label: "A4" },
                  { value: "auto", label: "Auto" },
                ]}
              />
            </div>
            <div>
              <p className="mb-1.5 text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">Márgenes</p>
              <Segmented
                label="Márgenes"
                value={margin}
                onChange={setMargin}
                options={[
                  { value: "small", label: "Pequeño" },
                  { value: "none", label: "Ninguno" },
                ]}
              />
            </div>
            <div className="flex items-center justify-between gap-3">
              <span className="text-sm">Unir en un solo PDF</span>
              <Switch checked={merge} onChange={setMerge} label="Unir en un solo PDF" />
            </div>
            <div className="flex items-center justify-between gap-3">
              <span className="min-w-0 truncate text-sm text-app-muted" title={folder ?? undefined}>
                {folder ? `Guardar en ${folder}` : "Guardar junto a la primera imagen"}
              </span>
              <div className="flex shrink-0 gap-2">
                <Button size="sm" onClick={() => void chooseFolder()}>
                  Elegir carpeta…
                </Button>
                {folder && (
                  <Button size="sm" onClick={() => setFolder(null)}>
                    Junto al original
                  </Button>
                )}
              </div>
            </div>
          </div>
        </Card>

        <WorkspaceAction>
          <Button variant="primary" disabled={items.length === 0 || busy} onClick={() => void create()}>
            Crear PDF
          </Button>
        </WorkspaceAction>
        <WorkspaceStatus>
          <p className="text-xs text-app-muted">{items.length ? "El resultado aparece en Tareas. Tus imágenes no se modifican." : "Añade imágenes o suéltalas en la ventana."}</p>
        </WorkspaceStatus>
    </ToolWorkspace>
  );
}
