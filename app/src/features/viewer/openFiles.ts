import { onOpenFiles, onOpenNotice, takePendingFiles } from "../../ipc/client";
import { useNav } from "../home/nav";
import { useSession } from "../session/store";
import { useViewer } from "./store";

/**
 * Abre PDF en pestañas y va al visor. Con una sesión abierta no se sale de ella: las pestañas
 * quedan listas para cuando se cierre.
 */
export function showInViewer(paths: string[]): void {
  const open = () => {
    for (const p of paths) void useViewer.getState().openPath(p);
  };
  const { go, setNotice } = useNav.getState();
  if (!useSession.getState().cursor) {
    // Las pestañas, solo si se llega al visor: con cambios sin aplicar, el usuario puede quedarse.
    go("viewer", open);
    return;
  }
  open();
  setNotice(
    paths.length === 1
      ? "El PDF está abierto en Documentos. Lo verás al cerrar la sesión."
      : "Los PDF están abiertos en Documentos. Los verás al cerrar la sesión.",
  );
}

/**
 * Rust emite el aviso de una apertura justo antes que sus archivos; pasado este margen, un aviso
 * ya no es de los archivos que llegan.
 */
const SAME_OPENING_MS = 1000;

/**
 * Abre en pestañas los PDF que llegan desde el sistema (rutas ya validadas en Rust). `notice` es
 * el aviso de esa misma apertura, que el cambio de pantalla no debe cerrar.
 */
export function openFromSystem(paths: string[], notice?: string): void {
  if (paths.length === 0) return;
  showInViewer(paths);
  if (notice) useNav.getState().setNotice(notice);
}

/**
 * Se suscribe a `app://open-files` y `app://open-notice` y DESPUÉS reclama lo del arranque en
 * frío: así ninguno se pierde. Devuelve la función para cancelar las suscripciones.
 */
export async function listenOpenFiles(): Promise<() => void> {
  const setNotice = (n: string) => useNav.getState().setNotice(n);
  /** Último aviso recibido que todavía no ha acompañado a ningún archivo. */
  let latest: { text: string; at: number } | null = null;
  const offFiles = await onOpenFiles((paths) => {
    // Solo si sigue a la vista (el usuario no lo ha cerrado ni lo ha sustituido otro).
    const own = latest && Date.now() - latest.at < SAME_OPENING_MS && useNav.getState().notice === latest.text;
    openFromSystem(paths, own ? latest?.text : undefined);
    latest = null;
  });
  let offNotice: (() => void) | undefined;
  const off = () => {
    offFiles();
    offNotice?.();
  };
  try {
    offNotice = await onOpenNotice((text) => {
      latest = { text, at: Date.now() };
      setNotice(text);
    });
    const pending = await takePendingFiles();
    const notice = pending.notices.join(" ") || undefined;
    if (notice) setNotice(notice);
    openFromSystem(pending.files, notice);
  } catch (e) {
    off();
    throw e;
  }
  return off;
}
