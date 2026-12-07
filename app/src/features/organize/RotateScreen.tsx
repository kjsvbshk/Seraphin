import { useMemo, useState } from "react";
import { Card } from "../../ui/Card";
import { fileName } from "../home/nav";
import { useArrangement } from "./arrangement";
import { PageGrid, type GridSource } from "./PageGrid";
import { Actions, OutputCard, PasswordGate, ScreenLayout, SingleFileCard, useOrganizeJob, useOrganizeList } from "./parts";
import { MAX_ITEMS, TOO_MANY, toRotation } from "./pages";
import { WorkspacePane } from "../workspace/Workspace";

export function RotateScreen() {
  const files = useOrganizeList("rotate");
  const file = files[0];
  const { items, setItems, restore } = useArrangement("rotate", files);
  const [folder, setFolder] = useState<string | null>(null);
  const op = toRotation(items);
  const task = useOrganizeJob(JSON.stringify([file?.id, op]));
  const sources = useMemo(
    () => new Map<string, GridSource>(files.map((f) => [f.id, { docId: f.docId, name: fileName(f.path), number: 1 }])),
    [files],
  );

  let reason: string | null = null;
  if (!file) reason = "Añade un PDF.";
  else if (file.status !== "ready") reason = "Todavía no se ha podido abrir el PDF.";
  else if ((file.pageCount ?? 0) > MAX_ITEMS) reason = TOO_MANY;
  else if (Object.keys(op.rotations).length === 0) reason = "Gira al menos una página.";

  return (
    <ScreenLayout paged={false} title="Rotar" accent="páginas" intro="Gira las páginas que estén torcidas y guarda una copia. El original no se modifica.">
      <PasswordGate list="rotate" items={files} />
      <SingleFileCard list="rotate" item={file} />
      <WorkspacePane>
        <Card title="Páginas">
          {items.length > 0 ? (
            <PageGrid key={file?.id} items={items} sources={sources} onChange={setItems} onRestore={restore} />
          ) : (
            <p className="text-sm text-app-muted">Aquí verás las miniaturas de las páginas.</p>
          )}
        </Card>
      </WorkspacePane>
      <OutputCard folder={folder} setFolder={setFolder} />
      <Actions
        label="Rotar PDF"
        reason={reason}
        task={task}
        onRun={() => {
          if (file) void task.submit(op, [file], folder, `Rotar · ${fileName(file.path)}`);
        }}
      />
    </ScreenLayout>
  );
}
