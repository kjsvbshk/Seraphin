import { useState } from "react";
import { Card } from "../../ui/Card";
import { Field } from "../../ui/Field";
import type { PdfItem } from "../organize/store";
import { buildDocSpec } from "./operation";
import { DocActions, DocScreen, useDocTask } from "./parts";

function UnlockForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const [owner, setOwner] = useState("");
  const task = useDocTask(item, "unlock");
  // Si ya pidió contraseña al abrirlo, es la que se envía.
  const opened = item?.password !== undefined;
  const ready = item?.status === "ready";

  return (
    <>
      {ready && (
        <Card title="Contraseña">
          {opened ? (
            <p className="text-sm text-app-muted">Se usará la contraseña con la que has abierto el PDF.</p>
          ) : (
            <div className="flex flex-col gap-3">
              <p className="text-sm text-app-muted">
                Este PDF abre sin contraseña. Si tiene restricciones para imprimir, copiar o editar, escribe la contraseña de propietario.
              </p>
              <Field
                label="Contraseña de propietario"
                type="password"
                autoComplete="off"
                spellCheck={false}
                value={owner}
                onChange={(e) => setOwner(e.target.value)}
                error={owner === "" ? task.passwordFailure : undefined}
              />
            </div>
          )}
        </Card>
      )}
      <DocActions
        label="Desbloquear PDF"
        verb="Desbloquear"
        reason={task.fileReason}
        task={task}
        folder={folder}
        setFolder={setFolder}
        passwordInField={!opened}
        onRun={(titulo) => {
          if (!item) return;
          const input = { path: item.path, password: item.password ?? owner };
          void task.submit(buildDocSpec({ op: "unlock" }, input, folder), titulo(item.path));
          setOwner("");
        }}
      />
    </>
  );
}

export function UnlockScreen() {
  return (
    <DocScreen
      list="unlock"
      title="Desbloquear"
      accent="PDF"
      intro="Guarda una copia sin contraseña ni restricciones. Necesitas conocer la contraseña: no sirve para averiguarla."
    >
      {(props) => <UnlockForm {...props} />}
    </DocScreen>
  );
}
