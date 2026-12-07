/**
 * El espacio de trabajo común de las herramientas, con la misma distribución que «Editar PDF»:
 * barra arriba (título, lo propio de la herramienta, vista y acción principal), páginas a la
 * izquierda, documento al centro, opciones a la derecha y estado abajo.
 *
 * La herramienta escribe sus opciones como hijos (van al panel derecho) y coloca el resto con
 * `WorkspaceCenter`, `WorkspaceRibbon`, `WorkspaceAction` y `WorkspaceStatus`, que lo llevan a su
 * sitio sin sacarlo de su árbol de React.
 */

import { ChevronLeft, ChevronRight } from "lucide-react";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { closeDocument, openDocument, pageUrl } from "../../ipc/client";
import type { PageSize } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { PageEditor, type PageEditorProps } from "../editor/PageEditor";
import { Thumbnails } from "../editor/workspace/Thumbnails";
import { Toolbar } from "../viewer/Toolbar";
import type { Zoom } from "../viewer/store";

/** El documento que se enseña: abierto en Rust y con las medidas de sus páginas. */
export interface WorkspaceDoc {
  docId?: string;
  pages?: PageSize[];
}

type Slot = "center" | "file" | "ribbon" | "action" | "status" | "output";

interface PageBinding {
  page: number;
  onPage: (page: number) => void;
}

interface WorkspaceApi {
  slots: Record<Slot, HTMLElement | null>;
  /** Página a la vista, desde 1. */
  page: number;
  setPage: (page: number) => void;
  zoom: Zoom;
  setZoom: (zoom: Zoom) => void;
  /** Avisa de que el centro lo pone la herramienta; devuelve cómo retirarlo. */
  claimCenter: () => () => void;
  /** La herramienta lleva su propia página: el espacio la sigue y la cambia a través de ella. */
  bindPage: (binding: PageBinding | null) => void;
}

const Ctx = createContext<WorkspaceApi | null>(null);

/** El espacio de trabajo en el que se está, si se está en uno. */
export const useWorkspace = () => useContext(Ctx);

function Portal({ slot, children }: { slot: Slot; children: ReactNode }) {
  const ws = useWorkspace();
  if (!ws) return <>{children}</>;
  const target = ws.slots[slot];
  return target ? createPortal(children, target) : null;
}

/** Lo que va en el centro, en lugar de la vista de solo lectura del documento. */
export function WorkspaceCenter({ children }: { children: ReactNode }) {
  const claim = useWorkspace()?.claimCenter;
  useLayoutEffect(() => claim?.(), [claim]);
  return (
    <Portal slot="center">
      <div className="min-h-0 flex-1">{children}</div>
    </Portal>
  );
}

/** Como `WorkspaceCenter`, para algo que no es una página (una rejilla, una lista): con margen y desplazamiento propios. */
export function WorkspacePane({ children }: { children: ReactNode }) {
  const inside = useWorkspace() !== null;
  if (!inside) return <>{children}</>;
  return (
    <WorkspaceCenter>
      <div className="scroll-thin flex h-full flex-col gap-3 overflow-y-auto p-4">{children}</div>
    </WorkspaceCenter>
  );
}

/**
 * Lo que conviene saber de la herramienta pero no se elige (avisos, límites, explicaciones): en el
 * panel va después de las opciones, para que estas queden a mano sin desplazarse.
 */
export function PanelNotes({ children }: { children: ReactNode }) {
  return <div className="order-last flex flex-col gap-3">{children}</div>;
}

/** Los controles propios de la herramienta, en la barra de arriba. */
export const WorkspaceRibbon = ({ children }: { children: ReactNode }) => <Portal slot="ribbon">{children}</Portal>;
/** El archivo con el que se trabaja y cómo cambiarlo, junto al título. */
export const WorkspaceFile = ({ children }: { children: ReactNode }) => <Portal slot="file">{children}</Portal>;
/** La acción principal, arriba a la derecha. */
export const WorkspaceAction = ({ children }: { children: ReactNode }) => <Portal slot="action">{children}</Portal>;
/** Dónde se guarda la copia, a la derecha de la barra de estado. */
export const WorkspaceOutput = ({ children }: { children: ReactNode }) => <Portal slot="output">{children}</Portal>;
/** Qué falta, el progreso y el resultado, en la barra de estado. */
export const WorkspaceStatus = ({ children }: { children: ReactNode }) => <Portal slot="status">{children}</Portal>;

/**
 * Abre un PDF solo para enseñarlo (las conversiones trabajan con la ruta, no con un documento
 * abierto) y lo cierra al cambiar o salir. Si pide contraseña o no se puede abrir, no hay vista:
 * la conversión lo dirá a su manera.
 */
export function useDocPreview(path: string | null): WorkspaceDoc | undefined {
  const [shown, setShown] = useState<{ path: string; doc: WorkspaceDoc } | null>(null);
  useEffect(() => {
    if (!path) return;
    let gone = false;
    let opened: string | undefined;
    const close = (id: string) => void closeDocument(id).catch(() => undefined);
    void (async () => {
      try {
        const info = await openDocument(path);
        if (!info?.doc_id) return;
        if (gone) close(info.doc_id);
        else {
          opened = info.doc_id;
          setShown({ path, doc: { docId: info.doc_id, pages: info.pages } });
        }
      } catch {
        // Sin vista previa.
      }
    })();
    return () => {
      gone = true;
      if (opened) close(opened);
    };
  }, [path]);
  return shown && shown.path === path ? shown.doc : undefined;
}

/** Puntos PDF a píxeles CSS al 100 %, como en el visor. */
const PX_PER_PT = 96 / 72;
const FALLBACK_WIDTH = 600;
const MARGIN = 16;
/** Alto del pie «Vista aproximada». */
const CAPTION = 28;

/**
 * Una página en solo lectura, ajustada al hueco o con el zoom dado. `overlay` pinta encima lo que
 * la herramienta añadiría (orientativo: la posición final la calcula Rust).
 */
export function PagePreview({
  doc,
  page,
  zoom,
  overlay,
}: {
  doc: WorkspaceDoc;
  /** Desde 1. */
  page: number;
  zoom: Zoom;
  overlay?: (scale: number, size: PageSize) => ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [space, setSpace] = useState<[number, number]>([0, 0]);
  const [broken, setBroken] = useState<string | null>(null);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => setSpace([Math.max(0, el.clientWidth - 2 * MARGIN), Math.max(0, el.clientHeight - 2 * MARGIN)]);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const pages = doc.pages ?? [];
  const total = pages.length;
  const current = Math.min(Math.max(1, page), Math.max(1, total));
  const size = pages[current - 1];
  if (!size || !(size[0] > 0) || !(size[1] > 0)) return null;
  // Con algo superpuesto va con su pie: se le deja sitio.
  const room = Math.max(0, space[1] - (overlay ? CAPTION : 0));
  const fit = space[0] > 0 && room > 0 ? Math.min(space[0], (room * size[0]) / size[1]) : space[0] || FALLBACK_WIDTH;
  const width = zoom === "fit" ? fit : size[0] * PX_PER_PT * zoom;
  const scale = width / size[0];
  const dpr = window.devicePixelRatio || 1;
  const src = doc.docId ? pageUrl(doc.docId, current - 1, Math.min(4096, width * dpr)) : null;
  const label = `Página ${current} de ${total}`;

  const sheet = (
    <div className="relative mx-auto overflow-hidden border border-app-line bg-app-card" style={{ width, height: size[1] * scale }}>
      {!src && (
        <p role="status" className="p-4 text-sm text-app-muted">
          Cargando la página…
        </p>
      )}
      {src && broken === src && (
        <p role="alert" className="p-4 text-sm text-app-danger">
          No se pudo mostrar la página.
        </p>
      )}
      {src && broken !== src && (
        <img src={src} alt={label} draggable={false} onError={() => setBroken(src)} className="block h-full w-full" />
      )}
      {overlay && (
        <div aria-hidden="true" className="pointer-events-none absolute inset-0 overflow-hidden font-[Helvetica,Arial,sans-serif] leading-none">
          {overlay(scale, size)}
        </div>
      )}
    </div>
  );

  return (
    <div ref={box} className="scroll-thin h-full overflow-auto p-4 [scrollbar-gutter:stable]">
      {overlay ? (
        <figure aria-label="Vista aproximada" className="flex flex-col items-center gap-2">
          {sheet}
          <figcaption className="text-xs text-app-muted">Vista aproximada · página {current}</figcaption>
        </figure>
      ) : (
        sheet
      )}
    </div>
  );
}

/**
 * El editor de página en el centro del espacio de trabajo, con su zoom y sus miniaturas. Fuera de
 * uno es el editor de siempre.
 */
export function WorkspacePage(props: Omit<PageEditorProps, "zoom" | "onZoom" | "fill">) {
  const ws = useWorkspace();
  const bind = ws?.bindPage;
  const onPage = useRef(props.onPage);
  onPage.current = props.onPage;
  useEffect(() => {
    bind?.({ page: props.page, onPage: (n) => onPage.current(n) });
  }, [bind, props.page]);
  useEffect(() => () => bind?.(null), [bind]);
  if (!ws) return <PageEditor {...props} />;
  return (
    <WorkspaceCenter>
      <PageEditor {...props} fill zoom={ws.zoom} onZoom={ws.setZoom} />
    </WorkspaceCenter>
  );
}

export function ToolWorkspace({
  title,
  accent,
  intro,
  doc,
  paged = true,
  children,
}: {
  title: string;
  /** La palabra del título que va en cursiva. */
  accent?: string;
  /** Qué hace la herramienta, en una línea, sobre sus opciones. */
  intro?: string;
  doc?: WorkspaceDoc;
  /** Se recorre página a página (miniaturas, zoom). En falso, el centro enseña otra cosa (una rejilla, una lista). */
  paged?: boolean;
  children: ReactNode;
}) {
  const [center, setCenter] = useState<HTMLElement | null>(null);
  const [file, setFile] = useState<HTMLElement | null>(null);
  const [ribbon, setRibbon] = useState<HTMLElement | null>(null);
  const [action, setAction] = useState<HTMLElement | null>(null);
  const [status, setStatus] = useState<HTMLElement | null>(null);
  const [output, setOutput] = useState<HTMLElement | null>(null);
  const [claims, setClaims] = useState(0);
  const [ownPage, setOwnPage] = useState(1);
  const [bound, setBound] = useState<PageBinding | null>(null);
  const [zoom, setZoom] = useState<Zoom>("fit");

  // Otro documento empieza por su primera página. Ajuste durante el render.
  const [shownDoc, setShownDoc] = useState(doc?.docId);
  if (shownDoc !== doc?.docId) {
    setShownDoc(doc?.docId);
    setOwnPage(1);
  }

  const claimCenter = useCallback(() => {
    setClaims((n) => n + 1);
    return () => setClaims((n) => n - 1);
  }, []);
  const bindPage = useCallback((binding: PageBinding | null) => setBound(binding), []);

  const pages = doc?.pages ?? [];
  const total = pages.length;
  const page = Math.min(Math.max(1, bound?.page ?? ownPage), Math.max(1, total));
  const boundOnPage = bound?.onPage;
  const setPage = useCallback(
    (n: number) => {
      if (boundOnPage) boundOnPage(n);
      else setOwnPage(n);
    },
    [boundOnPage],
  );

  const api = useMemo<WorkspaceApi>(
    () => ({ slots: { center, file, ribbon, action, status, output }, page, setPage, zoom, setZoom, claimCenter, bindPage }),
    [center, file, ribbon, action, status, output, page, setPage, zoom, claimCenter, bindPage],
  );

  const browsable = paged && total > 0;
  const goTo = (n: number) => setPage(Math.min(total, Math.max(1, n)));

  return (
    <Ctx.Provider value={api}>
      <div className="relative flex h-full min-h-0 flex-col overflow-hidden" data-workspace="">
        <header data-tour="ws-bar" className="flex min-h-11 items-center gap-3 border-b border-app-line bg-app-panel px-3 py-1.5">
          <h1 className="shrink-0 font-display text-base font-extrabold tracking-[-0.035em]">
            {title}
            {accent && (
              <>
                {" "}
                <span className="font-serif font-medium italic text-brand-cream">{accent}</span>
              </>
            )}
          </h1>
          <div
            ref={setFile}
            data-tour="ws-file"
            className="flex min-w-0 shrink items-center gap-2 border-l border-app-line pl-3 empty:hidden"
          />
          <div className="flex-1" />
          {browsable && (
            <Toolbar bare label="Página y zoom" zoom={zoom} page={page - 1} pageCount={total} onZoom={setZoom} onGoto={(i) => goTo(i + 1)}>
              <Button size="sm" aria-label="Página anterior" disabled={page <= 1} onClick={() => goTo(page - 1)}>
                <ChevronLeft size={14} aria-hidden="true" />
              </Button>
              <Button size="sm" aria-label="Página siguiente" disabled={page >= total} onClick={() => goTo(page + 1)}>
                <ChevronRight size={14} aria-hidden="true" />
              </Button>
            </Toolbar>
          )}
          <div ref={setAction} data-tour="ws-action" className="flex shrink-0 items-center gap-2 empty:hidden" />
        </header>
        <div
          ref={setRibbon}
          role="toolbar"
          aria-label="Cinta de herramientas"
          data-tour="ws-ribbon"
          className="scroll-thin flex items-center gap-2 overflow-x-auto border-b border-app-line bg-app-panel px-3 py-1.5 empty:hidden"
        />

        <div className="flex min-h-0 flex-1">
          {browsable && (
            <aside data-tour="ws-pages" className="hidden w-40 shrink-0 flex-col border-r border-app-line bg-app-panel lg:flex">
              <Thumbnails docId={doc?.docId} pages={pages} page={page} onPage={setPage} />
            </aside>
          )}
          <main aria-label="Documento" data-tour="ws-center" className="relative flex min-h-0 min-w-0 flex-1 flex-col bg-app-bg">
            <div ref={setCenter} className="flex min-h-0 flex-1 flex-col empty:hidden" />
            {claims === 0 &&
              (browsable && doc ? (
                <div className="min-h-0 flex-1">
                  <PagePreview doc={doc} page={page} zoom={zoom} />
                </div>
              ) : (
                <p className="m-auto max-w-xs p-6 text-center text-sm text-app-muted">
                  Aquí verás el documento en cuanto elijas un archivo. También puedes soltarlo en la ventana.
                </p>
              ))}
          </main>
          <aside
            aria-label="Opciones"
            data-tour="ws-options"
            className="scroll-thin relative flex w-80 shrink-0 flex-col gap-3 overflow-y-auto border-l border-app-line bg-app-panel p-3 xl:w-96 [&_p.text-sm.text-app-muted]:text-xs [&_p.text-sm.text-app-muted]:leading-relaxed"
          >
            {intro && <p className="text-xs leading-relaxed text-app-muted">{intro}</p>}
            {children}
          </aside>
        </div>

        <footer data-tour="ws-status" className="flex min-h-9 items-center gap-4 border-t border-app-line bg-app-panel px-3 py-1.5 text-xs">
          <div ref={setStatus} className="flex min-w-0 flex-1 flex-wrap items-center gap-x-4 gap-y-1" />
          <div ref={setOutput} data-tour="ws-output" className="flex min-w-0 shrink-0 items-center gap-2 empty:hidden" />
        </footer>
      </div>
    </Ctx.Provider>
  );
}
