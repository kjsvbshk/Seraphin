import { isSession } from "../session/store";
import { ArrowDown, ArrowUp, GripVertical, Trash2 } from "lucide-react";
import { useEffect, useState, type PointerEvent } from "react";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { fileName } from "../home/nav";
import { Actions, OutputCard, PasswordGate, ScreenLayout, addFromDialog, blockedFiles, itemStatus, useOrganizeJob, useOrganizeList } from "./parts";
import { useOrganize, type PdfItem } from "./store";
import { WorkspacePane } from "../workspace/Workspace";

export function MergeScreen() {
  const items = useOrganizeList("merge");
  const { move, remove, clear } = useOrganize.getState();
  const [folder, setFolder] = useState<string | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);
  const [announcement, setAnnouncement] = useState("");
  const task = useOrganizeJob(items.map((i) => i.id).join());

  // El puntero puede soltarse fuera de la lista: el arrastre termina en la ventana.
  useEffect(() => {
    if (!dragging) return;
    const end = () => setDragging(null);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
    return () => {
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
    };
  }, [dragging]);

  // Arrastre con eventos de puntero: el arrastre HTML5 no funciona porque Tauri intercepta
  // el de la ventana para recibir archivos. Con teclado están «Subir» y «Bajar».
  const startDrag = (e: PointerEvent<HTMLElement>, id: string) => {
    if (e.button !== 0) return;
    e.preventDefault();
    if (e.currentTarget.hasPointerCapture?.(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
    setDragging(id);
  };

  const step = (item: PdfItem, to: number) => {
    move("merge", item.id, to);
    setAnnouncement(`${fileName(item.path)}, posición ${to + 1} de ${items.length}`);
  };

  const run = () => void task.submit({ op: "merge" }, items, folder, `Unir ${items.length} PDF`);

  return (
    <ScreenLayout paged={false} title="Unir" accent="PDF" intro="Junta varios PDF en uno, en el orden de la lista. Tus originales no se modifican.">
      <PasswordGate list="merge" items={items} />
      <WorkspacePane>
      <Card title="Documentos">
        {items.length === 0 ? (
          <p className="text-sm text-app-muted">Suelta PDF en la ventana o añádelos con el botón.</p>
        ) : (
          <ol className="flex flex-col gap-2" aria-label="Documentos, en el orden de la unión">
            {items.map((item, i) => {
              const name = fileName(item.path);
              return (
                <li
                  key={item.id}
                  data-name={name}
                  onPointerEnter={() => {
                    if (dragging && dragging !== item.id) move("merge", dragging, i);
                  }}
                  className={`flex items-center gap-3 rounded-md border bg-app-card p-2 ${
                    dragging === item.id ? "border-brand-wine-hi" : "border-app-line"
                  }`}
                >
                  <span
                    aria-hidden="true"
                    title="Arrastrar para reordenar"
                    onPointerDown={(e) => startDrag(e, item.id)}
                    className="flex h-6 w-6 shrink-0 cursor-grab touch-none items-center justify-center text-app-muted"
                  >
                    <GripVertical size={14} />
                  </span>
                  <span className="w-5 shrink-0 text-center text-xs tabular-nums text-app-muted">{i + 1}</span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-sm" title={item.path}>
                      {name}
                    </span>
                    <span className={`block text-xs ${item.status === "error" ? "text-app-danger" : "text-app-muted"}`}>
                      {itemStatus(item)}
                    </span>
                  </span>
                  <div className="flex shrink-0 gap-1">
                    <Button size="sm" aria-label={`Subir ${name}`} title="Subir" disabled={i === 0} onClick={() => step(item, i - 1)}>
                      <ArrowUp size={14} aria-hidden="true" />
                    </Button>
                    <Button
                      size="sm"
                      aria-label={`Bajar ${name}`}
                      title="Bajar"
                      disabled={i === items.length - 1}
                      onClick={() => step(item, i + 1)}
                    >
                      <ArrowDown size={14} aria-hidden="true" />
                    </Button>
                    <Button size="sm" aria-label={`Quitar ${name}`} title="Quitar" disabled={isSession(item.path)} onClick={() => remove("merge", item.id)}>
                      <Trash2 size={14} aria-hidden="true" />
                    </Button>
                  </div>
                </li>
              );
            })}
          </ol>
        )}
        <p aria-live="polite" className="sr-only">
          {announcement}
        </p>
        <div className="mt-3 flex gap-2">
          <Button onClick={() => void addFromDialog("merge", true)}>Añadir PDF</Button>
          {items.length > 0 && !items.some((item) => isSession(item.path)) && <Button onClick={() => clear("merge")}>Vaciar lista</Button>}
        </div>
      </Card>
      </WorkspacePane>
      <OutputCard folder={folder} setFolder={setFolder} beside="Guardar junto al primer PDF" />
      <Actions label="Unir PDF" reason={items.length < 2 ? "Añade al menos dos PDF." : blockedFiles(items)} task={task} onRun={run} />
    </ScreenLayout>
  );
}
