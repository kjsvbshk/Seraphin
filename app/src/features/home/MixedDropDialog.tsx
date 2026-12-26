import { useEffect, useId, useRef } from "react";
import { Button } from "../../ui/Button";
import { destination, resolveMixedDrop, useMixedDrop } from "./drop";
import { fileName } from "./nav";

const LABELS = {
  viewer: "Ver PDF",
  "images-to-pdf": "Imágenes a PDF",
  "to-pdf": "Convertir a PDF",
};

export function MixedDropDialog() {
  const { actions, paths } = useMixedDrop();
  const ref = useRef<HTMLDialogElement>(null);
  const title = useId();
  const open = paths.length > 0;
  useEffect(() => {
    const dialog = ref.current;
    if (!open || !dialog) return;
    dialog.showModal();
    return () => dialog.close();
  }, [open]);

  if (!open) return null;
  const skipped = new Set(actions.find((action) => action.kind === "unsupported")?.paths);
  return (
    <dialog
      ref={ref}
      aria-labelledby={title}
      onCancel={() => resolveMixedDrop(null)}
      onKeyDown={(event) => event.stopPropagation()}
      className="m-auto w-full max-w-xl rounded-lg border border-app-line bg-app-panel p-5 text-app-text backdrop:bg-app-bg/80"
    >
      <h2 id={title} className="font-display text-xl font-bold">¿Con qué grupo quieres empezar?</h2>
      <p className="mt-2 text-sm text-app-muted">
        Cada grupo se abrirá en su herramienta. Podrás volver a los demás desde Inicio.
        No se guardará ninguna copia hasta que lo decidas.
      </p>
      <ol className="scroll-thin my-4 max-h-44 list-decimal overflow-y-auto rounded-md bg-app-card py-2 pl-9 pr-3 text-sm" tabIndex={0}>
        {paths.map((path, index) => (
          <li key={index} className="break-words py-1">
            {fileName(path)}
            {skipped.has(path) && <span className="text-app-danger"> · Se omitirá por formato incompatible</span>}
          </li>
        ))}
      </ol>
      <div className="flex flex-wrap gap-2">
        {actions.map((action) => {
          const id = destination(action);
          return id && (
            <Button key={id} onClick={() => resolveMixedDrop(id)}>
              {LABELS[id]} ({action.paths.length})
            </Button>
          );
        })}
        <Button onClick={() => resolveMixedDrop(null)}>Cancelar</Button>
      </div>
    </dialog>
  );
}
