import { isSession } from "../session/store";
import { CircleAlert, Trash2 } from "lucide-react";
import { useMemo, useState } from "react";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { fileName } from "../home/nav";
import { useArrangement } from "./arrangement";
import { isNoop } from "./operation";
import { PageGrid, type GridSource } from "./PageGrid";
import {
  Actions,
  NOOP,
  OutputCard,
  PasswordGate,
  ScreenLayout,
  addFromDialog,
  blockedFiles,
  itemStatus,
  useOrganizeJob,
  useOrganizeList,
} from "./parts";
import { MAX_ITEMS, TOO_MANY, toOperation } from "./pages";
import { useOrganize } from "./store";
import { WorkspacePane } from "../workspace/Workspace";

export function OrganizeScreen() {
  const files = useOrganizeList("organize");
  const { remove, clear } = useOrganize.getState();
  const { items, setItems, restore } = useArrangement("organize", files);
  const [folder, setFolder] = useState<string | null>(null);
  const { op, inputs } = useMemo(() => toOperation(items, files), [items, files]);
  const task = useOrganizeJob(JSON.stringify([inputs.map((i) => i.id), op]));
  const sources = useMemo(
    () =>
      new Map<string, GridSource>(
        files.map((f, i) => [f.id, { docId: f.docId, name: fileName(f.path), number: i + 1 }]),
      ),
    [files],
  );

  let reason: string | null = files.length === 0 ? "Añade un PDF." : blockedFiles(files);
  if (!reason) {
    if (items.length === 0) reason = "No queda ninguna página.";
    else if (inputs.length === 0) reason = "Deja al menos una página de un PDF.";
    else if (items.length > MAX_ITEMS) reason = TOO_MANY;
    else if (isNoop(op, inputs.map((i) => i.pageCount ?? 0))) reason = NOOP;
  }

  return (
    <ScreenLayout
      paged={false}
      title="Organizar"
      accent="páginas"
      intro="Ordena, gira, quita o añade páginas, también de varios PDF. Se guarda una copia: tus originales no se modifican."
    >
      <PasswordGate list="organize" items={files} />
      <Card title="Documentos">
        {files.length === 0 ? (
          <p className="text-sm text-app-muted">Suelta PDF en la ventana o añádelos con el botón.</p>
        ) : (
          <ol className="flex flex-col gap-1" aria-label="Documentos">
            {files.map((f, i) => {
              const name = fileName(f.path);
              return (
                <li key={f.id} className="flex items-center gap-3 rounded-md border border-app-line bg-app-card p-2">
                  <span className="shrink-0 text-xs tabular-nums text-app-muted">PDF {i + 1}</span>
                  <span className="min-w-0 flex-1 truncate text-sm" title={f.path}>
                    {name}
                  </span>
                  <span
                    className={`flex min-w-0 items-center gap-1 text-xs ${f.status === "error" ? "text-app-danger" : "text-app-muted"}`}
                  >
                    {f.status === "error" && <CircleAlert size={14} className="shrink-0" aria-hidden="true" />}
                    {itemStatus(f)}
                  </span>
                  <Button size="sm" aria-label={`Quitar ${name}`} title="Quitar" disabled={isSession(f.path)} onClick={() => remove("organize", f.id)}>
                    <Trash2 size={14} aria-hidden="true" />
                  </Button>
                </li>
              );
            })}
          </ol>
        )}
        <div className="mt-3 flex gap-2">
          <Button onClick={() => void addFromDialog("organize", true)}>Añadir PDF</Button>
          {files.length > 0 && !files.some((item) => isSession(item.path)) && <Button onClick={() => clear("organize")}>Vaciar lista</Button>}
        </div>
      </Card>
      <WorkspacePane>
        <Card title="Páginas">
          {files.some((f) => f.pages) ? (
            <PageGrid items={items} sources={sources} reorder onChange={setItems} onRestore={restore} />
          ) : (
            <p className="text-sm text-app-muted">Aquí verás las miniaturas de las páginas.</p>
          )}
        </Card>
      </WorkspacePane>
      <OutputCard folder={folder} setFolder={setFolder} beside="Guardar junto al primer PDF que uses" />
      <Actions
        label="Organizar PDF"
        reason={reason}
        task={task}
        onRun={() => {
          const listed = inputs.map((input) => ({ ...input, position: files.indexOf(input) + 1 }));
          void task.submit(op, listed, folder, `Organizar · ${fileName(inputs[0].path)}`);
        }}
      />
    </ScreenLayout>
  );
}
