import { File, FileUp, FolderOpen, Image, Layers, Search, ShieldCheck, Sparkles, Star } from "lucide-react";
import { useId, useState } from "react";
import { pickFiles, pickPdfs } from "../../ipc/native";
import { imageExtensions, useCapabilities } from "../capabilities/store";
import { docExtensions } from "../convert/formats";
import { FOCUS_RING } from "../../ui/focus";
import { rememberPassword } from "../organize/store";
import { useViewer } from "../viewer/store";
import { startSession } from "../session/store";
import { handleDrop } from "./drop";
import { isPdfListScreen, useNav, type OfficeTarget } from "./nav";
import { matchesTool, toolInfo } from "./toolInfo";
import { CATEGORIAS, TOOLS, toolAvailable, type Categoria, type ToolDef } from "./tools";

/** Abre el selector de PDF y los muestra en el visor (una pestaña por archivo). */
export async function openPdfDialog(): Promise<void> {
  const paths = await pickPdfs(true);
  if (!paths.length) return;
  useNav.getState().go("viewer", () => {
    for (const p of paths) void useViewer.getState().openPath(p);
  });
}

/** Lo mismo que soltarlos: los PDF van al visor y el resto, a su herramienta. */
async function selectFiles(): Promise<void> {
  try {
    const { caps } = useCapabilities.getState();
    const paths = await pickFiles({
      title: "Seleccionar archivos",
      filterName: "PDF, imágenes y documentos",
      extensions: [...new Set(["pdf", ...imageExtensions(caps), ...docExtensions(caps)])],
    });
    if (paths.length) handleDrop(paths);
  } catch {
    useNav.getState().setNotice("No se pudo abrir el selector de archivos.");
  }
}

const OFFICE_TARGET: Record<string, OfficeTarget> = {
  "pdf-to-word": "docx",
  "pdf-to-excel": "xlsx",
  "pdf-to-pptx": "pptx",
};

/** Abre la pantalla de una herramienta; `then` se ejecuta al llegar. */
export function launch(tool: ToolDef, then?: () => void) {
  const nav = useNav.getState();
  if (isPdfListScreen(tool.id)) {
    nav.go(tool.id, then);
    return;
  }
  switch (tool.id) {
    case "view-pdf":
      void openPdfDialog().catch(() => nav.setNotice("No se pudo abrir el selector de archivos."));
      break;
    case "images-to-pdf":
      nav.go("images-to-pdf", then);
      break;
    case "doc-to-pdf":
    case "sheet-to-pdf":
    case "slides-to-pdf":
    case "web-to-pdf":
      nav.go("to-pdf", then);
      break;
    case "pdf-to-word":
    case "pdf-to-excel":
    case "pdf-to-pptx":
      nav.setOfficeTarget(OFFICE_TARGET[tool.id] ?? "docx");
      nav.go("from-pdf", then);
      break;
    case "pdf-ocr":
      nav.go("ocr-pdf", then);
      break;
    case "pdf-to-jpg":
    case "pdf-to-png":
      nav.setImageFormat(tool.id === "pdf-to-jpg" ? "jpg" : "png");
      nav.go("pdf-to-images", then);
      break;
  }
}

/**
 * Abre una herramienta con un PDF ya cargado (el del visor). La contraseña con la que se abrió,
 * si la hubo, va con él para no pedirla dos veces.
 */
export function openWith(tool: ToolDef, file: { path: string; password?: string }) {
  if (file.password) rememberPassword(file.path, file.password);
  launch(tool, () => handleDrop([file.path]));
}

/** ¿Parte la herramienta de un PDF (y no es el propio visor)? */
export const worksOnPdf = (tool: ToolDef) => tool.id !== "view-pdf" && tool.acepta.includes("pdf");

/**
 * Una herramienta: su icono a la izquierda, su nombre y qué hace. `compact`, para un panel
 * estrecho: solo icono y nombre (lo que hace sigue siendo su descripción).
 */
export function ToolCard({
  tool,
  onLaunch = launch,
  compact = false,
}: {
  tool: ToolDef;
  onLaunch?: (tool: ToolDef) => void;
  compact?: boolean;
}) {
  const caps = useCapabilities((s) => s.caps);
  const hintId = useId();
  const { icono: Icon, descripcion } = toolInfo(tool.id);
  const ready = toolAvailable(tool, caps);
  const hint = ready
    ? descripcion
    : tool.requiere === "digital_sign"
      ? "La firma con certificado requiere un sistema y un motor compatibles. Revisa Ajustes."
      : "Falta un motor compatible. Revisa el estado de los motores en Ajustes.";
  if (compact) {
    return (
      <button
        type="button"
        data-tool={tool.id}
        aria-disabled={!ready}
        aria-describedby={hintId}
        title={hint}
        onClick={() => ready && onLaunch(tool)}
        className={
          `relative flex min-h-9 items-center gap-2 rounded-md border border-app-line bg-app-card px-2 py-1.5 text-left ${FOCUS_RING} ` +
          (ready ? "hover:border-brand-wine-hi focus-visible:border-brand-wine-hi" : "cursor-not-allowed")
        }
      >
        <Icon size={15} strokeWidth={1.75} aria-hidden="true" className={`shrink-0 ${ready ? "text-brand-cream" : "text-app-muted"}`} />
        <span className={`min-w-0 flex-1 text-xs font-medium leading-tight ${ready ? "text-app-text" : "text-app-muted"}`}>{tool.nombre}</span>
        <span id={hintId} className="sr-only" aria-hidden="true">
          {hint}
        </span>
      </button>
    );
  }
  return (
    <button
      type="button"
      data-tool={tool.id}
      aria-disabled={!ready}
      aria-describedby={hintId}
      onClick={() => ready && onLaunch(tool)}
      className={
        `group flex min-w-0 flex-1 min-h-[78px] items-center gap-[11px] rounded-[10px] border border-app-text/15 bg-app-card py-2 pl-[11px] pr-7 text-left ${FOCUS_RING} ` +
        (ready ? "hover:border-brand-wine-hi focus-visible:border-brand-wine-hi" : "cursor-not-allowed")
      }
    >
      <span
        aria-hidden="true"
        className={
          "flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-brand-wine/40 bg-brand-wine/15 " +
          (ready ? "text-brand-cream group-hover:border-brand-wine-hi" : "text-app-muted")
        }
      >
        <Icon size={16} strokeWidth={1.75} />
      </span>
      <span className="min-w-0 flex-1">
        <span className={`block text-[13px] font-bold ${ready ? "text-app-text" : "text-app-muted"}`}>{tool.nombre}</span>
        {/* Fuera del nombre accesible: es su descripción. */}
        <span id={hintId} aria-hidden="true" className="mt-0.5 block text-xs leading-snug text-app-text/70">
          {hint}
        </span>
      </span>
      {!ready && (
        <span aria-hidden="true" className="max-w-20 text-xs text-app-muted">
          No disponible
        </span>
      )}
    </button>
  );
}

type Shown = Categoria | "Principales" | "Todas" | "Favoritas";
const FILTERS: readonly Shown[] = ["Principales", "Todas", "Favoritas", ...CATEGORIAS];
const FAVORITES = "sp-favorite-tools";
const DEFAULT_FAVORITES = ["merge", "pdf-ocr"];
/** Las de «Principales», en su orden. */
const MAIN = ["merge", "compress", "edit", "split", "images-to-pdf", "pdf-ocr"];

function readFavorites(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(FAVORITES) ?? "null");
    if (Array.isArray(saved)) {
      return TOOLS.filter((tool) => saved.includes(tool.id)).map((tool) => tool.id);
    }
  } catch {
    // Almacenamiento deshabilitado o ilegible.
  }
  return DEFAULT_FAVORITES;
}

const ACTION = `inline-flex h-10 items-center gap-2.5 rounded-lg border px-[17px] text-[13px] font-bold ${FOCUS_RING}`;
const SHEET = "absolute flex h-14 w-[42px] items-center justify-center rounded-[7px] border border-brand-cream-lo/70 bg-brand-wine/15 text-brand-cream-lo";

/** Tres hojas en abanico: adorno de la zona para soltar. */
function Sheets() {
  return (
    <div aria-hidden="true" className="relative flex h-[68px] w-[100px] items-center justify-center">
      <span className={`${SHEET} left-[7px] top-[9px] -rotate-[15deg]`}>
        <Image size={14} strokeWidth={1.5} />
      </span>
      <span className={`${SHEET} right-[7px] top-[9px] rotate-[15deg]`}>
        <File size={14} strokeWidth={1.5} />
      </span>
      <span className="relative flex h-16 w-[51px] items-center justify-center rounded-lg border border-brand-wine-hi bg-brand-wine text-brand-onwine shadow-lg">
        <FileUp size={16} strokeWidth={1.75} />
      </span>
    </div>
  );
}

function DropZone() {
  const office = useCapabilities((s) => s.caps?.engines.find((e) => e.id === "ms_office"));
  return (
    <section
      aria-label="Zona para soltar archivos"
      data-tour="home-drop"
      // Con el ratón vale toda la zona; con el teclado, el botón.
      onClick={(e) => {
        if (!(e.target as HTMLElement).closest("button")) void selectFiles();
      }}
      className="flex min-h-[287px] shrink-0 cursor-pointer flex-col items-center justify-center rounded-2xl border border-dashed border-brand-wine-hi/80 bg-app-card/50 bg-[radial-gradient(ellipse_65%_100%_at_50%_0%,color-mix(in_srgb,var(--color-brand-wine)_32%,transparent),transparent)] px-4 py-6 text-center"
    >
      <Sheets />
      <h1 className="mt-6 text-[25px] font-bold leading-8 tracking-[-0.03em]">
        Arrastra y suelta tus archivos <span className="ml-0.5 font-serif text-[27px] tracking-normal font-medium italic text-brand-cream">aquí</span>
      </h1>
      <p className="mt-2 text-[13px] text-app-text/70">PDF, imágenes y documentos. Selecciona qué hacer después.</p>
      <div className="mt-4 flex flex-wrap justify-center gap-2.5">
        <button type="button" onClick={() => void selectFiles()} className={`${ACTION} border-brand-cream-lo/25 bg-brand-wine-hi text-brand-onwine shadow-md hover:border-brand-cream-lo/60 active:bg-brand-wine`}>
          <FolderOpen size={16} aria-hidden="true" />
          Seleccionar archivos
        </button>
        <button
          type="button"
          title="Combina varias herramientas y guarda al final"
          onClick={() => void startSession()}
          className={`${ACTION} border-app-text/20 bg-app-card text-app-text hover:border-brand-wine-hi`}
        >
          <Layers size={16} aria-hidden="true" />
          Trabajar en sesión
        </button>
      </div>
      <p className="mt-3.5 flex items-center gap-2 text-xs text-app-text/70">
        <ShieldCheck size={15} className="shrink-0 text-brand-cream" aria-hidden="true" />
        {office && office.availability !== "disabled"
          ? "Office puede descargar recursos vinculados. Revisa el permiso en Ajustes."
          : "Procesamiento local · Tus archivos permanecen en tu equipo"}
      </p>
    </section>
  );
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export function Home() {
  const [shown, setShown] = useState<Shown>("Principales");
  const [favorites, setFavorites] = useState(readFavorites);
  const [query, setQuery] = useState("");
  const searching = query.trim() !== "";
  const toggleFavorite = (id: string) => {
    const next = favorites.includes(id) ? favorites.filter((value) => value !== id) : [...favorites, id];
    setFavorites(next);
    try {
      localStorage.setItem(FAVORITES, JSON.stringify(next));
    } catch {
      // El cambio se mantiene en esta vista aunque no haya almacenamiento local.
    }
  };
  const several = searching || shown === "Todas";
  const inGroup = (group: Shown): ToolDef[] => {
    if (group === "Principales") return MAIN.flatMap((id) => TOOLS.find((tool) => tool.id === id) ?? []);
    if (group === "Favoritas") return TOOLS.filter((tool) => favorites.includes(tool.id));
    return TOOLS.filter((tool) => tool.categoria === group && matchesTool(tool, query));
  };
  const sections = (several ? CATEGORIAS : [shown])
    .map((group) => ({ group, tools: inGroup(group) }))
    .filter(({ tools }) => tools.length > 0);
  const count = sections.reduce((sum, { tools }) => sum + tools.length, 0);
  const summary = searching
    ? plural(count, "resultado", "resultados")
    : shown === "Principales"
      ? plural(count, "herramienta principal", "herramientas principales")
      : shown === "Favoritas"
        ? plural(count, "herramienta favorita", "herramientas favoritas")
        : plural(count, "herramienta", "herramientas");

  return (
    <div className="scroll-thin h-full overflow-y-auto bg-app-panel">
      <div className="mx-auto flex min-h-full max-w-[1180px] flex-col px-[18px] pt-[18px]">
        <DropZone />

        <section aria-label="Herramientas" data-tour="home-tools" className="flex flex-1 flex-col pt-6">
          <div className="flex items-center justify-between gap-4">
            <h2 className="text-lg font-bold tracking-[-0.02em]">Herramientas</h2>
            <label className="relative block w-[290px]">
              <Search size={15} aria-hidden="true" className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-app-muted" />
              <input
                type="search"
                aria-label="Buscar una herramienta"
                placeholder="Buscar herramienta..."
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape" && query) {
                    e.preventDefault();
                    setQuery("");
                  }
                }}
                className="h-9 w-full rounded-md border border-app-text/15 bg-app-card pl-9 pr-2.5 text-[13px] text-app-text outline-none placeholder:text-app-muted focus:border-brand-wine-hi"
              />
            </label>
          </div>

          <nav aria-label="Categorías" data-tour="home-categories" className="mt-3 flex flex-wrap gap-1.5 border-b border-app-line pb-3">
            {FILTERS.map((filter) => {
              const active = !searching && shown === filter;
              return (
                <button
                  key={filter}
                  type="button"
                  aria-pressed={active}
                  onClick={() => {
                    setShown(filter);
                    setQuery("");
                  }}
                  className={
                    `h-[33px] rounded-md border px-2.5 text-[12.5px] ${FOCUS_RING} ` +
                    (active
                      ? "border-brand-wine-hi/70 bg-brand-wine/35 font-bold text-brand-cream"
                      : "border-transparent text-app-text/70 hover:text-app-text")
                  }
                >
                  {filter}
                </button>
              );
            })}
          </nav>

          <div className="mt-3.5 flex flex-col gap-4">
            {sections.length === 0 && (
              <p role="status" className="text-sm text-app-muted">
                {searching ? `Ninguna herramienta coincide con «${query.trim()}».` : "Marca la estrella de una herramienta en Todas para añadirla aquí."}
              </p>
            )}
            {sections.map(({ group, tools }) => (
              <div key={group}>
                <h3 className={several ? "mb-2 text-xs font-bold uppercase tracking-[0.14em] text-brand-cream-lo" : "sr-only"}>{group}</h3>
                <div className="grid grid-cols-2 gap-2">
                  {tools.map((t) => {
                    const favorite = favorites.includes(t.id);
                    return (
                      <div key={t.id} className="relative flex min-w-0">
                        <ToolCard tool={t} />
                        <button
                          type="button"
                          className={`absolute right-[5px] top-[7px] rounded-md p-1.5 hover:text-brand-cream ${FOCUS_RING} ${favorite ? "text-brand-cream" : "text-app-muted"}`}
                          aria-label={`Favorita, ${t.nombre}`}
                          aria-pressed={favorite}
                          title={favorite ? "Quitar de favoritas" : "Añadir a favoritas"}
                          onClick={() => toggleFavorite(t.id)}
                        >
                          <Star size={16} strokeWidth={1.5} fill={favorite ? "currentColor" : "none"} aria-hidden="true" />
                        </button>
                      </div>
                    );
                  })}
                </div>
              </div>
            ))}
          </div>

          <footer className="mt-auto flex items-center justify-between py-3.5 text-[11.5px] text-app-muted">
            <span className="flex items-center gap-1.5">
              <Sparkles size={15} strokeWidth={1.5} aria-hidden="true" />
              {summary}
            </span>
            <span>Seraphin PDF</span>
          </footer>
        </section>
      </div>
    </div>
  );
}
