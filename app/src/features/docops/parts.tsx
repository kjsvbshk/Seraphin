/** Lo común de las seis pantallas, sobre las piezas de `organize/parts`. */

import { useEffect, useState, type ReactNode } from "react";
import { pageUrl } from "../../ipc/client";
import type { PageSize } from "../../ipc/types";
import { Card } from "../../ui/Card";
import { Field } from "../../ui/Field";
import { fileName } from "../home/nav";
import { errorText } from "../ocr/store";
import { Actions, OutputCard, PasswordGate, ScreenLayout, SingleFileCard, docOf, useOrganizeList, useTaskJob } from "../organize/parts";
import { rangeError } from "../organize/ranges";
import type { ListId, PdfItem } from "../organize/store";
import { PagePreview, WorkspaceCenter, useWorkspace } from "../workspace/Workspace";

export type DocListId = Extract<ListId, "protect" | "unlock" | "flatten" | "compress" | "page-numbers" | "watermark" | "crop" | "forms" | "pdf-to-pdfa" | "digital-sign" | "edit" | "sign" | "redact" | "annotate">;

const UNAVAILABLE = "Esta herramienta no está disponible en este equipo.";
const LABEL_CLS = "block text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted";

export function Labelled({ label, htmlFor, children }: { label: string; htmlFor?: string; children: ReactNode }) {
  return (
    <div className="space-y-1.5">
      {htmlFor ? (
        <label htmlFor={htmlFor} className={LABEL_CLS}>
          {label}
        </label>
      ) : (
        // El grupo de opciones ya lleva este mismo nombre (`aria-label`).
        <p className={LABEL_CLS} aria-hidden="true">
          {label}
        </p>
      )}
      {children}
    </div>
  );
}

/**
 * Estructura de una pantalla: archivo (pidiendo su contraseña si la necesita), opciones, salida,
 * resultado y botón. `children` son las opciones; se reinician al cambiar o quitar el PDF, no al
 * añadirlo.
 */
export function DocScreen({
  list,
  title,
  accent,
  intro,
  guard,
  children,
}: {
  list: DocListId;
  title: string;
  accent: string;
  intro: string;
  /** Envuelve cambiar o quitar el PDF (para confirmar lo que se perdería). */
  guard?: (action: () => void) => void;
  children: (props: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) => ReactNode;
}) {
  const items = useOrganizeList(list);
  const item = items[0];
  const [folder, setFolder] = useState<string | null>(null);
  // De qué PDF son las opciones. Ajuste durante el render: solo se remontan al dejar uno.
  const [owner, setOwner] = useState({ id: item?.id, key: 0 });
  if (owner.id !== item?.id) setOwner({ id: item?.id, key: owner.id === undefined ? owner.key : owner.key + 1 });
  return (
    <ScreenLayout title={title} accent={accent} intro={intro} doc={docOf(item)}>
      <PasswordGate list={list} items={items} />
      <SingleFileCard list={list} item={item} guard={guard} />
      <div key={owner.key} className="contents">
        {children({ item, folder, setFolder })}
      </div>
    </ScreenLayout>
  );
}

/**
 * Salida, resultado y botón principal. `version` resume las opciones visibles (sin contraseñas):
 * al cambiar, el resultado anterior deja de mostrarse.
 */
export function useDocTask(item: PdfItem | undefined, version: string) {
  const task = useTaskJob(version);
  const failed = task.job?.estado === "error" && task.job.error?.code === "password" ? task.job.error : null;
  let fileReason: string | null = null;
  if (!item) fileReason = "Añade un PDF.";
  else if (item.status !== "ready") fileReason = "Todavía no se ha podido abrir el PDF.";
  return {
    ...task,
    fileReason,
    passwordFailure: failed ? errorText(failed, "La contraseña no es correcta.") : undefined,
  };
}

export function DocActions({
  label,
  verb,
  reason,
  task,
  folder,
  setFolder,
  onRun,
  passwordInField = false,
}: {
  label: string;
  /** Comienzo del título de la tarea («Proteger · informe.pdf»). */
  verb: string;
  reason: string | null;
  task: ReturnType<typeof useDocTask>;
  folder: string | null;
  setFolder: (f: string | null) => void;
  /** Lanza la tarea con el título dado. */
  onRun: (titulo: (path: string) => string) => void;
  /** La pantalla ya muestra el fallo de contraseña junto a su campo: no repetirlo. */
  passwordInField?: boolean;
}) {
  const shown = passwordInField && task.passwordFailure ? { ...task, job: undefined } : task;
  return (
    <>
      <OutputCard folder={folder} setFolder={setFolder} />
      <Actions
        label={label}
        reason={reason}
        task={shown}
        unavailable={UNAVAILABLE}
        onRun={() => onRun((path) => `${verb} · ${fileName(path)}`)}
      />
    </>
  );
}

/** Rangos opcionales de páginas y su error. */
export function usePageRanges(item: PdfItem | undefined) {
  const [text, setText] = useState("");
  const total = item?.status === "ready" ? (item.pageCount ?? 0) : null;
  const written = text.trim();
  const error = written !== "" && total !== null ? rangeError(written, total) : null;
  return { text, setText, written, error, total };
}

export function PagesField({ ranges }: { ranges: ReturnType<typeof usePageRanges> }) {
  return (
    <Field
      label="Páginas (vacío = todas)"
      value={ranges.text}
      placeholder="1-3, 5, 8-"
      autoComplete="off"
      spellCheck={false}
      onChange={(e) => ranges.setText(e.target.value)}
      error={ranges.error ?? undefined}
    />
  );
}

/** Ancho de la vista aproximada fuera del espacio de trabajo, en píxeles CSS. */
const PREVIEW_WIDTH = 240;

/**
 * La página con lo que se le pondría encima. `children` recibe los píxeles por punto y el tamaño
 * de la página en puntos. Es orientativa: la posición final la calcula Rust. En el espacio de
 * trabajo ocupa el centro y sigue a las miniaturas; `page` es por la que empieza.
 */
export function Preview({
  item,
  page,
  children,
}: {
  item: PdfItem | undefined;
  /** Primera página afectada (desde 1). */
  page: number;
  children: (scale: number, size: PageSize) => ReactNode;
}) {
  const ws = useWorkspace();
  const setPage = ws?.setPage;
  // Al cambiar las páginas elegidas se va a la primera de ellas.
  useEffect(() => setPage?.(page), [setPage, page]);
  const shown = ws ? ws.page : page;
  const size = item?.pages?.[shown - 1];
  if (!item || !size || !(size[0] > 0) || !(size[1] > 0)) return null;
  if (ws) {
    return (
      <WorkspaceCenter>
        <PagePreview doc={{ docId: item.docId, pages: item.pages }} page={shown} zoom={ws.zoom} overlay={children} />
      </WorkspaceCenter>
    );
  }
  const scale = PREVIEW_WIDTH / size[0];
  const dpr = window.devicePixelRatio || 1;
  return (
    <Card title="Vista previa">
      <figure aria-label="Vista aproximada" className="flex flex-col items-center gap-2">
        <div
          className="relative overflow-hidden rounded-sm border border-app-line bg-app-card"
          style={{ width: PREVIEW_WIDTH, height: size[1] * scale }}
        >
          {item.docId && (
            <img src={pageUrl(item.docId, shown - 1, PREVIEW_WIDTH * dpr)} alt="" draggable={false} className="h-full w-full" />
          )}
          <div aria-hidden="true" className="pointer-events-none absolute inset-0 overflow-hidden font-[Helvetica,Arial,sans-serif] leading-none">
            {children(scale, size)}
          </div>
        </div>
        <figcaption className="text-xs text-app-muted">Vista aproximada · página {shown}</figcaption>
      </figure>
    </Card>
  );
}
