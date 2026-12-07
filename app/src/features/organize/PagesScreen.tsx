/** «Extraer páginas» y «Borrar páginas»: una caja de rangos y miniaturas que la reflejan. */

import { useMemo, useState } from "react";
import { Card } from "../../ui/Card";
import { Field } from "../../ui/Field";
import { fileName } from "../home/nav";
import { isNoop } from "./operation";
import { PageThumbs } from "./PageThumbs";
import { Actions, NOOP, OutputCard, PasswordGate, ScreenLayout, SingleFileCard, useOrganizeJob, useOrganizeList } from "./parts";
import { formatRanges, parseRanges, rangeError } from "./ranges";
import type { ListId, PdfItem } from "./store";
import { WorkspacePane } from "../workspace/Workspace";

type Mode = "extract" | "delete";

const COPY = {
  extract: {
    list: "extract-pages",
    title: "Extraer",
    intro: "Crea un PDF nuevo solo con las páginas que elijas, en el orden en que las escribas. El original no se modifica.",
    field: "Páginas que quieres extraer",
    button: "Extraer páginas",
    selected: "se extraerá",
  },
  delete: {
    list: "delete-pages",
    title: "Borrar",
    intro: "Crea una copia del PDF sin las páginas que elijas. El original no se modifica.",
    field: "Páginas que quieres borrar",
    button: "Borrar páginas",
    selected: "se borrará",
  },
} as const satisfies Record<Mode, { list: ListId } & Record<string, string>>;

function PagesForm({
  mode,
  item,
  folder,
  setFolder,
}: {
  mode: Mode;
  item: PdfItem | undefined;
  folder: string | null;
  setFolder: (f: string | null) => void;
}) {
  const copy = COPY[mode];
  const [text, setText] = useState("");
  const task = useOrganizeJob(text);
  const total = item?.status === "ready" ? (item.pageCount ?? 0) : null;
  const written = text.trim() !== "";
  const parsed = useMemo(() => (total === null ? null : parseRanges(text, total)), [text, total]);
  const selected = useMemo(() => new Set(parsed ?? []), [parsed]);
  const invalid = written && total !== null && parsed === null;

  let error = invalid ? rangeError(text, total) : null;
  if (mode === "delete" && total !== null && total > 0 && selected.size === total) {
    error = "No puedes borrar todas las páginas.";
  }

  let reason: string | null = null;
  if (!item) reason = "Añade un PDF.";
  else if (total === null) reason = "Todavía no se ha podido abrir el PDF.";
  else if (!written) reason = "Elige las páginas.";
  else if (error) reason = "Corrige las páginas elegidas.";
  else if (isNoop({ op: mode, pages: text }, [total])) reason = NOOP;

  // Marcar o desmarcar desde las miniaturas; un texto a medias no se pisa.
  const toggle = (page: number) => {
    if (invalid) return;
    const pages = parsed ?? [];
    setText(formatRanges(pages.includes(page) ? pages.filter((p) => p !== page) : [...pages, page]));
  };

  return (
    <>
      <Card title="Páginas">
        <div className="flex flex-col gap-3">
          <Field
            label={copy.field}
            value={text}
            placeholder="1-3, 5, 8-"
            autoComplete="off"
            spellCheck={false}
            onChange={(e) => setText(e.target.value)}
            error={error ?? undefined}
          />
          {total !== null && item?.pages ? (
            <>
              <p className="text-xs text-app-muted">
                También puedes pulsar las miniaturas: muévete con las flechas y marca con Espacio o Intro.
              </p>
              <WorkspacePane>
                <PageThumbs
                  docId={item.docId}
                  pages={item.pages}
                  selected={selected}
                  selectedLabel={copy.selected}
                  tone={mode === "delete" ? "danger" : "brand"}
                  disabled={invalid}
                  onToggle={toggle}
                />
              </WorkspacePane>
            </>
          ) : (
            <p className="text-sm text-app-muted">Aquí verás las miniaturas de las páginas.</p>
          )}
        </div>
      </Card>
      <OutputCard folder={folder} setFolder={setFolder} />
      <Actions
        label={copy.button}
        reason={reason}
        task={task}
        onRun={() => {
          if (item) void task.submit({ op: mode, pages: text.trim() }, [item], folder, `${copy.button} · ${fileName(item.path)}`);
        }}
      />
    </>
  );
}

export function PagesScreen({ mode }: { mode: Mode }) {
  const copy = COPY[mode];
  const items = useOrganizeList(copy.list);
  const item = items[0];
  const [folder, setFolder] = useState<string | null>(null);
  return (
    <ScreenLayout paged={false} title={copy.title} accent="páginas" intro={copy.intro}>
      <PasswordGate list={copy.list} items={items} />
      <SingleFileCard list={copy.list} item={item} />
      <PagesForm key={item?.id ?? ""} mode={mode} item={item} folder={folder} setFolder={setFolder} />
    </ScreenLayout>
  );
}
