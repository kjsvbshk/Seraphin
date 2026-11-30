import type { PdfItem } from "../organize/store";
import { buildDocSpec } from "./operation";
import { DocActions, DocScreen, useDocTask } from "./parts";

function FlattenForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const task = useDocTask(item, "flatten");
  return (
    <DocActions
      label="Aplanar PDF"
      verb="Aplanar"
      reason={task.fileReason}
      task={task}
      folder={folder}
      setFolder={setFolder}
      onRun={(titulo) => {
        if (item) void task.submit(buildDocSpec({ op: "flatten" }, item, folder), titulo(item.path));
      }}
    />
  );
}

export function FlattenScreen() {
  return (
    <DocScreen
      list="flatten"
      title="Aplanar"
      accent="PDF"
      intro="Funde los campos de formulario y las anotaciones con la página para que ya no se puedan cambiar. El original no se modifica."
    >
      {(props) => <FlattenForm {...props} />}
    </DocScreen>
  );
}
