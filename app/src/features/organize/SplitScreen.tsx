import { Trash2 } from "lucide-react";
import { useState } from "react";
import type { OrganizeOperation } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Field } from "../../ui/Field";
import { Segmented } from "../../ui/Segmented";
import { fileName } from "../home/nav";
import { isNoop } from "./operation";
import { Actions, NOOP, OutputCard, PasswordGate, ScreenLayout, SingleFileCard, docOf, useOrganizeJob, useOrganizeList } from "./parts";
import { rangeError } from "./ranges";
import type { PdfItem } from "./store";

type Mode = "ranges" | "each";

function SplitForm({
  item,
  mode,
  setMode,
  folder,
  setFolder,
}: {
  item: PdfItem | undefined;
  mode: Mode;
  setMode: (m: Mode) => void;
  folder: string | null;
  setFolder: (f: string | null) => void;
}) {
  const [ranges, setRanges] = useState([{ key: 0, text: "" }]);
  const total = item?.status === "ready" ? (item.pageCount ?? 0) : null;
  const errors = ranges.map((r) => (total !== null && r.text.trim() !== "" ? rangeError(r.text, total) : null));
  const op: OrganizeOperation = {
    op: "split",
    mode: mode === "each" ? "each" : { ranges: ranges.map((r) => r.text.trim()) },
  };
  const task = useOrganizeJob(JSON.stringify(op));

  let reason: string | null = null;
  if (!item) reason = "Añade un PDF.";
  else if (total === null) reason = "Todavía no se ha podido abrir el PDF.";
  else if (mode === "each") {
    if (isNoop(op, [total])) reason = "Este PDF tiene una sola página: no hay nada que dividir.";
  } else if (ranges.some((r) => r.text.trim() === "")) reason = "Escribe las páginas de cada archivo.";
  else if (errors.some(Boolean)) reason = "Corrige los rangos marcados.";
  else if (isNoop(op, [total])) reason = NOOP;

  const edit = (key: number, text: string) => setRanges((all) => all.map((r) => (r.key === key ? { ...r, text } : r)));

  return (
    <>
      <Card title="Cómo dividir">
        <div className="flex flex-col gap-3">
          <Segmented
            label="Cómo dividir"
            value={mode}
            onChange={setMode}
            options={[
              { value: "ranges", label: "Por rangos" },
              { value: "each", label: "Una por archivo" },
            ]}
          />
          {mode === "each" ? (
            <p className="text-sm text-app-muted">Cada página se guarda en su propio PDF, todos dentro de un ZIP.</p>
          ) : (
            <>
              <p className="text-xs text-app-muted">
                Cada caja es un archivo de salida, por ejemplo 1-3, 5, 8-. Con varios archivos recibes un ZIP.
              </p>
              {ranges.map((r, i) => (
                <div key={r.key} className="flex items-start gap-2">
                  <div className="min-w-0 flex-1">
                    <Field
                      label={`Páginas del archivo ${i + 1}`}
                      value={r.text}
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(e) => edit(r.key, e.target.value)}
                      error={errors[i] ?? undefined}
                    />
                  </div>
                  {ranges.length > 1 && (
                    <Button
                      size="sm"
                      className="mt-6"
                      aria-label={`Quitar archivo ${i + 1}`}
                      title="Quitar"
                      onClick={() => setRanges((all) => all.filter((x) => x.key !== r.key))}
                    >
                      <Trash2 size={14} aria-hidden="true" />
                    </Button>
                  )}
                </div>
              ))}
              <div>
                <Button onClick={() => setRanges((all) => [...all, { key: all[all.length - 1].key + 1, text: "" }])}>
                  Añadir otro archivo
                </Button>
              </div>
            </>
          )}
        </div>
      </Card>
      <OutputCard folder={folder} setFolder={setFolder} />
      <Actions
        label="Dividir PDF"
        reason={reason}
        task={task}
        onRun={() => {
          if (item) void task.submit(op, [item], folder, `Dividir · ${fileName(item.path)}`);
        }}
      />
    </>
  );
}

export function SplitScreen() {
  const items = useOrganizeList("split");
  const item = items[0];
  // El modo y la carpeta no dependen del PDF; los rangos y el resultado sí.
  const [mode, setMode] = useState<Mode>("ranges");
  const [folder, setFolder] = useState<string | null>(null);
  return (
    <ScreenLayout doc={docOf(item)} title="Dividir" accent="PDF" intro="Reparte las páginas de un PDF en varios archivos. El original no se modifica.">
      <PasswordGate list="split" items={items} />
      <SingleFileCard list="split" item={item} />
      <SplitForm key={item?.id ?? ""} item={item} mode={mode} setMode={setMode} folder={folder} setFolder={setFolder} />
    </ScreenLayout>
  );
}
