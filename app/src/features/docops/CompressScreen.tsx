import { useState } from "react";
import type { CompressLevel } from "../../ipc/types";
import { Card } from "../../ui/Card";
import { Segmented } from "../../ui/Segmented";
import type { PdfItem } from "../organize/store";
import { buildDocSpec } from "./operation";
import { LEVELS } from "./options";
import { DocActions, DocScreen, useDocTask } from "./parts";

function CompressForm({
  item,
  level,
  setLevel,
  folder,
  setFolder,
}: {
  item: PdfItem | undefined;
  level: CompressLevel;
  setLevel: (l: CompressLevel) => void;
  folder: string | null;
  setFolder: (f: string | null) => void;
}) {
  const task = useDocTask(item, level);
  return (
    <>
      <Card title="Cuánto comprimir">
        <div className="flex flex-col gap-3">
          <Segmented label="Cuánto comprimir" value={level} onChange={setLevel} options={LEVELS} />
          <p className="text-xs text-app-muted">
            Reduce sobre todo las imágenes. Si la copia no sale más pequeña, no se guarda nada y te lo decimos.
          </p>
        </div>
      </Card>
      <DocActions
        label="Comprimir PDF"
        verb="Comprimir"
        reason={task.fileReason}
        task={task}
        folder={folder}
        setFolder={setFolder}
        onRun={(titulo) => {
          if (item) void task.submit(buildDocSpec({ op: "compress", level }, item, folder), titulo(item.path));
        }}
      />
    </>
  );
}

export function CompressScreen() {
  // El nivel no depende del PDF elegido.
  const [level, setLevel] = useState<CompressLevel>("normal");
  return (
    <DocScreen list="compress" title="Comprimir" accent="PDF" intro="Guarda una copia que pese menos. El original no se modifica.">
      {(props) => <CompressForm {...props} level={level} setLevel={setLevel} />}
    </DocScreen>
  );
}
