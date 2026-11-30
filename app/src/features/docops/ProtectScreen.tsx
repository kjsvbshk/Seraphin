import { useState } from "react";
import { Card } from "../../ui/Card";
import { Field } from "../../ui/Field";
import type { PdfItem } from "../organize/store";
import { buildDocSpec } from "./operation";
import { passwordError } from "./options";
import { DocActions, DocScreen, useDocTask } from "./parts";

function ProtectForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const [password, setPassword] = useState("");
  const [repeat, setRepeat] = useState("");
  const [current, setCurrent] = useState("");
  const [show, setShow] = useState(false);
  const task = useDocTask(item, "protect");

  const invalid = password === "" ? null : passwordError(password);
  const mismatch = repeat !== "" && repeat !== password ? "Las contraseñas no coinciden." : null;
  // Solo hace falta si el PDF abre sin contraseña pero tiene restricciones: lo dice Rust al probar.
  const askCurrent = item?.password === undefined && (task.passwordFailure !== undefined || current !== "");

  let reason = task.fileReason;
  if (!reason && (password === "" || repeat === "")) reason = "Escribe la contraseña dos veces.";
  else if (!reason && invalid) reason = "Corrige la contraseña.";
  else if (!reason && mismatch) reason = "Las contraseñas no coinciden.";

  const type = show ? "text" : "password";

  return (
    <>
      <Card title="Contraseña">
        <div className="flex flex-col gap-3">
          <Field
            label="Contraseña nueva"
            type={type}
            autoComplete="new-password"
            spellCheck={false}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            error={invalid ?? undefined}
          />
          <Field
            label="Repite la contraseña"
            type={type}
            autoComplete="new-password"
            spellCheck={false}
            value={repeat}
            onChange={(e) => setRepeat(e.target.value)}
            error={mismatch ?? undefined}
          />
          {askCurrent && (
            <Field
              label="Contraseña actual del PDF"
              // Aparece tras el fallo: es lo siguiente que hay que escribir.
              autoFocus
              type={type}
              autoComplete="off"
              spellCheck={false}
              value={current}
              onChange={(e) => setCurrent(e.target.value)}
              error={current === "" ? task.passwordFailure : undefined}
            />
          )}
          <label className="flex items-center gap-2 text-xs text-app-muted">
            <input type="checkbox" className="h-3.5 w-3.5 accent-brand-wine-hi" checked={show} onChange={(e) => setShow(e.target.checked)} />
            Mostrar las contraseñas
          </label>
          <p className="text-xs text-app-muted">Guárdala bien: sin ella no se puede abrir la copia y no hay forma de recuperarla.</p>
        </div>
      </Card>
      <DocActions
        label="Proteger PDF"
        verb="Proteger"
        reason={reason}
        task={task}
        folder={folder}
        setFolder={setFolder}
        passwordInField={item?.password === undefined}
        onRun={(titulo) => {
          if (!item) return;
          const input = { path: item.path, password: item.password ?? current };
          void task.submit(buildDocSpec({ op: "protect", new_password: password }, input, folder), titulo(item.path));
          // Las contraseñas no se conservan una vez enviadas.
          setPassword("");
          setRepeat("");
          setCurrent("");
        }}
      />
    </>
  );
}

export function ProtectScreen() {
  return (
    <DocScreen list="protect" title="Proteger" accent="PDF" intro="Guarda una copia cifrada que pide contraseña para abrirse. El original no se modifica.">
      {(props) => <ProtectForm {...props} />}
    </DocScreen>
  );
}
