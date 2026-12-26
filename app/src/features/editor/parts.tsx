import { useSession } from "../session/store";
/** Lo común de las pantallas del editor (Editar, Firmar, Redactar, Rellenar y Anotar). */

import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { closeDiscardingChanges, onCloseRequested, saveSignatureImage, setUnsavedChanges } from "../../ipc/client";
import type { PageSize } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Field } from "../../ui/Field";
import { useNav } from "../home/nav";
import { errorText } from "../ocr/store";
import type { PdfItem } from "../organize/store";
import { buildDocSpec } from "../docops/operation";
import { DocActions, useDocTask } from "../docops/parts";
import { bounds, moveBy, resizeBy, round, type Geometry } from "./geometry";
import { buildEditorOperation, itemsProblem } from "./operation";
import { type EditorItem, type PageEditorProps } from "./PageEditor";
import { WorkspacePage } from "../workspace/Workspace";
import { isDirty, useEditor, type PlacedItem } from "./store";
import { ElementVisual } from "./visuals";

/** Diálogo propio (nunca `confirm()`): el foco no sale de él y Escape lo cierra sin perder nada. */
function DiscardDialog() {
  const pending = useEditor((s) => s.pending);
  if (!pending) return null;
  return <Dialog />;
}

function Dialog() {
  const titleId = useId();
  const textId = useId();
  const box = useRef<HTMLDivElement>(null);
  const typed = useEditor((s) => (s.unsaved ? s.unsavedWhat : null));
  const keep = () => useEditor.getState().cancelDiscard();

  // En el documento, no en el diálogo: si el foco se pierde, Escape y Tab siguen valiendo.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" && e.key !== "Tab") return;
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        useEditor.getState().cancelDiscard();
        return;
      }
      const buttons = [...(box.current?.querySelectorAll("button") ?? [])];
      const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
      const next = at < 0 ? 0 : (at + (e.shiftKey ? -1 : 1) + buttons.length) % buttons.length;
      buttons[next]?.focus();
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, []);

  useEffect(() => {
    const before = document.activeElement;
    box.current?.querySelector("button")?.focus();
    return () => {
      if (before instanceof HTMLElement && before.isConnected) before.focus();
    };
  }, []);

  return (
    <div
      className="fixed inset-0 z-40 flex items-center justify-center bg-app-bg/85 p-6"
      // Un clic en el fondo no se lleva el foco del diálogo.
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) e.preventDefault();
      }}
    >
      <div
        ref={box}
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={textId}
        className="w-full max-w-sm rounded-lg border border-app-line bg-app-panel p-4 shadow-xl"
      >
        <h2 id={titleId} className="text-[11px] font-bold uppercase tracking-[0.14em] text-brand-cream-lo">
          Tienes cambios sin aplicar
        </h2>
        <p id={textId} className="mt-2 text-sm">
          Si sigues, se pierde lo que has {typed ?? "colocado sobre las páginas"}. El PDF original no
          cambia.
        </p>
        <div className="mt-4 flex justify-end gap-2">
          <Button onClick={keep}>Seguir editando</Button>
          <Button variant="primary" onClick={() => useEditor.getState().confirmDiscard()}>
            Descartar cambios
          </Button>
        </div>
      </div>
    </div>
  );
}

/** Cierra la ventana; si no se puede, lo dice. */
function closeWindow() {
  closeDiscardingChanges().catch(() => useNav.getState().setNotice("No se pudo cerrar la ventana."));
}

/**
 * Mientras la pantalla está a la vista, salir de ella o cerrar la ventana con cambios sin aplicar
 * pide confirmación; al irse, se olvida todo (también la firma).
 *
 * Rust sabe en cada momento si hay cambios: sin ellos, la ventana se cierra sin esperar a la
 * interfaz; con ellos, detiene el cierre y avisa (`onCloseRequested`).
 */
export function EditorGuard() {
  useEffect(() => {
    useNav.setState({ leaveGuard: (leave) => useEditor.getState().guard(leave) });
    if (useSession.getState().cursor) {
      return () => {
        useNav.setState({ leaveGuard: null });
        useEditor.getState().reset();
      };
    }
    let sent = false;
    const send = (unsaved: boolean) => {
      if (unsaved === sent) return;
      sent = unsaved;
      // Si no llega, cerrar no pregunta: lo mismo que antes de saberlo.
      setUnsavedChanges(unsaved).catch(() => undefined);
    };
    const offDirty = useEditor.subscribe((s) => send(isDirty(s)));
    let disposed = false;
    let offClose: (() => void) | undefined;
    onCloseRequested(() => {
      // La respuesta inmediata: sin ella, Rust deja pasar el siguiente intento de cerrar.
      setUnsavedChanges(isDirty(useEditor.getState())).catch(() => undefined);
      useEditor.getState().guard(closeWindow);
    })
      .then((off) => {
        if (disposed) off();
        else offClose = off;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      offClose?.();
      offDirty();
      useNav.setState({ leaveGuard: null });
      useEditor.getState().reset();
      send(false);
    };
  }, []);
  return <DiscardDialog />;
}

/** Para los botones que cambian o quitan el PDF. */
export const guardChange = (action: () => void) => useEditor.getState().guard(action);

const toEditorItem = (name: (item: PlacedItem) => string) => (item: PlacedItem): EditorItem => {
  const { element } = item;
  return {
    id: item.id,
    page: item.page,
    geometry: element,
    label: name(item),
    keepRatio: element.type === "image",
    resizable: element.type !== "text",
    anchorOnly: element.type === "text",
    render: (scale) => <ElementVisual element={element} scale={scale} />,
  };
};

/** La tarjeta «Página»: el editor con lo colocado en el almacén. */
export function EditorCard({
  item,
  name,
  ...props
}: {
  item: PdfItem | undefined;
  name: (item: PlacedItem) => string;
} & Pick<PageEditorProps, "page" | "onPage" | "tool" | "onCreate" | "onActivate">) {
  const items = useEditor((s) => s.items);
  const selectedId = useEditor((s) => s.selectedId);

  const change = (id: string, geometry: Geometry) => {
    const current = useEditor.getState().items.find((i) => i.id === id);
    // Las geometrías conservan los demás campos del elemento.
    if (current) useEditor.getState().update(id, { ...current.element, ...geometry } as PlacedItem["element"]);
  };

  let empty: ReactNode = null;
  if (!item) empty = "Añade un PDF para ver sus páginas.";
  else if (item.status === "loading") empty = "Abriendo el PDF…";
  else if (item.status !== "ready" || !item.pages) empty = "Todavía no se pueden mostrar las páginas.";

  return empty ? (
      <Card title="Página">
        <p role="status" className="text-sm text-app-muted">
          {empty}
        </p>
      </Card>
    ) : (
        <WorkspacePage
          {...props}
          docId={item?.docId}
          pages={item?.pages ?? []}
          items={items.map(toEditorItem(name))}
          selectedId={selectedId}
          onSelect={useEditor.getState().select}
          onChange={change}
          onDelete={useEditor.getState().remove}
        />
  );
}

/** Caja numérica: aplica lo escrito en cuanto es un número dentro de los límites. */
export function NumberField({
  label,
  value,
  min,
  max,
  onChange,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  onChange: (value: number) => void;
}) {
  const [draft, setDraft] = useState(String(value));
  const [seen, setSeen] = useState(value);
  const [editing, setEditing] = useState(false);
  // Ajuste durante el render: si el valor cambia por fuera (arrastre, flechas), se muestra. Con
  // el foco en la caja no se toca: un valor a medio escribir puede quedar recortado («1» de «150»).
  if (seen !== value) {
    setSeen(value);
    if (!editing) setDraft(String(value));
  }
  const parsed = Number(draft.trim().replace(",", "."));
  const valid = draft.trim() !== "" && parsed >= min && parsed <= max;
  return (
    <Field
      label={label}
      inputMode="decimal"
      autoComplete="off"
      value={draft}
      error={valid ? undefined : `Escribe un número de ${min} a ${max}.`}
      onFocus={() => setEditing(true)}
      onBlur={() => {
        setEditing(false);
        setDraft(String(value));
      }}
      onChange={(e) => {
        setDraft(e.target.value);
        const next = Number(e.target.value.trim().replace(",", "."));
        if (e.target.value.trim() !== "" && next >= min && next <= max) onChange(round(next));
      }}
    />
  );
}

/** Posición y tamaño con números: la alternativa a arrastrar. */
export function GeometryFields({
  geometry,
  page,
  resizable,
  keepRatio,
  anchorOnly = false,
  columns = 4,
  onChange,
}: {
  anchorOnly?: boolean;
  /** Cajas por fila (2 en un panel estrecho). */
  columns?: 2 | 4;
  geometry: Geometry;
  page: PageSize;
  resizable: boolean;
  keepRatio: boolean;
  onChange: (geometry: Geometry) => void;
}) {
  const box = bounds(geometry);
  const max = Math.ceil(Math.max(...page));
  return (
    <div className={`grid gap-2 ${columns === 2 ? "grid-cols-2" : "grid-cols-4"}`}>
      <NumberField label="Posición X" value={box.x} min={0} max={max} onChange={(x) => onChange(moveBy(geometry, x - box.x, 0, page, anchorOnly))} />
      <NumberField label="Posición Y" value={box.y} min={0} max={max} onChange={(y) => onChange(moveBy(geometry, 0, y - box.y, page, anchorOnly))} />
      {resizable && !("from" in geometry) && (
        <>
          <NumberField label="Ancho" value={box.w} min={1} max={max} onChange={(w) => onChange(resizeBy(geometry, w - box.w, 0, page, keepRatio))} />
          <NumberField label="Alto" value={box.h} min={1} max={max} onChange={(h) => onChange(resizeBy(geometry, 0, h - box.h, page, keepRatio))} />
        </>
      )}
      {"from" in geometry && (
        <>
          <NumberField label="Final X" value={geometry.to[0]} min={0} max={max} onChange={(x) => onChange(resizeBy(geometry, x - geometry.to[0], 0, page))} />
          <NumberField label="Final Y" value={geometry.to[1]} min={0} max={max} onChange={(y) => onChange(resizeBy(geometry, 0, y - geometry.to[1], page))} />
        </>
      )}
    </div>
  );
}

/** Lo que el usuario tiene que saber antes de aplicar. */
export function Warning({ children }: { children: ReactNode }) {
  return <p className="text-xs leading-relaxed text-brand-cream-lo">{children}</p>;
}

/**
 * Salida, resultado y botón: guarda las imágenes generadas, lanza la tarea con lo que había al
 * pulsar y, cuando termina, da los cambios por aplicados.
 */
export function EditorActions({
  op,
  label,
  verb,
  nothing,
  item,
  folder,
  setFolder,
}: {
  op: "edit" | "sign";
  label: string;
  verb: string;
  /** Qué se dice mientras no hay nada colocado. */
  nothing: string;
  item: PdfItem | undefined;
  folder: string | null;
  setFolder: (f: string | null) => void;
}) {
  const items = useEditor((s) => s.items);
  const revision = useEditor((s) => s.revision);
  const task = useDocTask(item, String(revision));
  const [preparing, setPreparing] = useState(false);
  const state = task.job?.estado;

  // Un resultado visible es el de lo que se ve (si se cambia algo, deja de mostrarse).
  useEffect(() => {
    if (state === "hecho") useEditor.getState().markApplied(useEditor.getState().revision);
  }, [state]);

  const reason = task.fileReason ?? (items.length === 0 ? nothing : itemsProblem(items));

  const run = async (titulo: (path: string) => string) => {
    if (!item) return;
    setPreparing(true);
    try {
      const built = await buildEditorOperation(op, items, saveSignatureImage);
      await task.submit(buildDocSpec(built.op, item, folder, built.images), titulo(item.path));
    } catch (e) {
      useNav.getState().setNotice(errorText(e, "No se pudo preparar la firma."));
    } finally {
      setPreparing(false);
    }
  };

  return (
    <DocActions
      label={label}
      verb={verb}
      reason={reason}
      task={{ ...task, busy: task.busy || preparing }}
      folder={folder}
      setFolder={setFolder}
      onRun={(titulo) => void run(titulo)}
    />
  );
}
