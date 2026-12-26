import { FileOutput, FileText, Images, Search, Star } from "lucide-react";
import { useId, useState } from "react";
import { pickPdfs } from "../../ipc/native";
import { Button } from "../../ui/Button";
import { useCapabilities } from "../capabilities/store";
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

const VIEW_PDF_TOOL: ToolDef = TOOLS.find((t) => t.id === "view-pdf") ?? TOOLS[0];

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
        `group flex min-w-0 flex-1 min-h-16 items-center gap-3 rounded-lg border border-app-line bg-app-card py-2 pl-3 pr-11 text-left ${FOCUS_RING} ` +
        (ready ? "hover:border-brand-wine-hi focus-visible:border-brand-wine-hi" : "cursor-not-allowed")
      }
    >
      <span
        aria-hidden="true"
        className={
          "flex h-9 w-9 shrink-0 items-center justify-center rounded-md border border-app-line bg-app-panel " +
          (ready ? "text-brand-cream group-hover:border-brand-wine-hi" : "text-app-muted")
        }
      >
        <Icon size={18} strokeWidth={1.75} />
      </span>
      <span className="min-w-0 flex-1">
        <span className={`block text-sm font-semibold ${ready ? "text-app-text" : "text-app-muted"}`}>{tool.nombre}</span>
        {/* Fuera del nombre accesible: es su descripción. */}
        <span id={hintId} aria-hidden="true" className="block text-[13px] leading-snug text-app-muted">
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

const GRID = "grid grid-cols-[repeat(auto-fill,minmax(17rem,1fr))] gap-3";

type Shown = Categoria | "Todas" | "Favoritas";
const FAVORITES = "sp-favorite-tools";
const QUICK = ["merge", "compress", "sign", "pdf-ocr"];

function readFavorites(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(FAVORITES) ?? "null");
    if (Array.isArray(saved)) {
      return TOOLS.filter((tool) => saved.includes(tool.id)).map((tool) => tool.id);
    }
  } catch {
    // Almacenamiento deshabilitado o ilegible.
  }
  return QUICK;
}

export function Home() {
  const go = useNav((s) => s.go);
  const office = useCapabilities((s) => s.caps?.engines.find((e) => e.id === "ms_office"));
  const [shown, setShown] = useState<Shown>("Todas");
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
  const all = !searching && shown === "Todas";
  const onlyFavorites = !searching && shown === "Favoritas";
  const categories: readonly Shown[] = onlyFavorites ? ["Favoritas"] : searching || all ? CATEGORIAS : [shown];
  const sections = categories
    .map((cat) => ({
      cat,
      tools: TOOLS.filter((tool) =>
        cat === "Favoritas" ? favorites.includes(tool.id) : tool.categoria === cat && matchesTool(tool, query),
      ),
    }))
    .filter((group) => group.tools.length > 0);
  const several = sections.length > 1 || searching || all;

  return (
    <div className="flex h-full min-h-0 flex-col gap-3 p-4">
      <section
        aria-label="Zona para soltar archivos"
        data-tour="home-drop"
        className="flex shrink-0 flex-wrap items-center gap-x-4 gap-y-2 rounded-lg border border-dashed border-app-line bg-app-panel px-4 py-3"
      >
        <FileText size={22} className="shrink-0 text-brand-cream-lo" aria-hidden="true" />
        <div className="min-w-0 flex-1">
          <h1 className="font-display text-xl font-extrabold tracking-[-0.035em]">
            Suelta tus archivos <span className="font-serif font-medium italic text-brand-cream">aquí</span>
          </h1>
          <p className="text-sm text-app-muted">
            {office && office.availability !== "disabled"
              ? "Office puede descargar recursos vinculados. Revisa el permiso en Ajustes."
              : "Elige una herramienta para trabajar en tu equipo."}
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button variant="primary" title="Combina varias herramientas y guarda al final" onClick={() => void startSession()}>
            Trabajar en sesión
          </Button>
          <Button onClick={() => launch(VIEW_PDF_TOOL)}>
            <FileText size={14} aria-hidden="true" />
            Abrir PDF
          </Button>
          <Button onClick={() => go("images-to-pdf")}>
            <Images size={14} aria-hidden="true" />
            Imágenes a PDF
          </Button>
          <Button onClick={() => go("to-pdf")}>
            <FileOutput size={14} aria-hidden="true" />
            Convertir a PDF
          </Button>
        </div>
      </section>

      <div className="flex min-h-0 flex-1 gap-3">
        <nav
          aria-label="Categorías"
          data-tour="home-categories"
          className="scroll-thin flex w-48 shrink-0 flex-col gap-1 overflow-y-auto rounded-lg border border-app-line bg-app-panel p-2"
        >
          {(["Todas", "Favoritas", ...CATEGORIAS] as Shown[]).map((cat) => {
            const active = !searching && shown === cat;
            return (
              <button
                key={cat}
                type="button"
                aria-pressed={active}
                onClick={() => {
                  setShown(cat);
                  setQuery("");
                }}
                className={
                  `rounded-md px-2.5 py-1.5 text-left text-sm ${FOCUS_RING} ` +
                  (active ? "bg-brand-wine text-brand-onwine" : "text-app-muted hover:text-app-text")
                }
              >
                {cat}
              </button>
            );
          })}
        </nav>

        <section
          aria-label="Herramientas"
          data-tour="home-tools"
          className="flex min-h-0 min-w-0 flex-1 flex-col gap-3 rounded-lg border border-app-line bg-app-panel p-3"
        >
          <label className="relative block shrink-0">
            <Search size={14} aria-hidden="true" className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-app-muted" />
            <input
              type="search"
              aria-label="Buscar una herramienta"
              placeholder="Buscar por herramienta o tarea, como reducir peso…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape" && query) {
                  e.preventDefault();
                  setQuery("");
                }
              }}
              className="w-full rounded-md border border-app-line bg-app-card py-1.5 pl-8 pr-2.5 text-sm text-app-text outline-none focus:border-brand-wine-hi"
            />
          </label>
          <div className="scroll-thin flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto">
            {sections.length === 0 && (
              <p role="status" className="text-sm text-app-muted">
                {searching ? `Ninguna herramienta coincide con «${query.trim()}».` : "Marca la estrella de una herramienta en Todas para añadirla aquí."}
              </p>
            )}
            {sections.map(({ cat, tools }) => (
              <div key={cat}>
                <h2
                  className={
                    several ? "mb-2 text-xs font-bold uppercase tracking-[0.14em] text-brand-cream-lo" : "sr-only"
                  }
                >
                  {cat}
                </h2>
                <div className={GRID}>
                  {tools.map((t) => (
                    <div key={t.id} className="relative flex min-w-0">
                      <ToolCard tool={t} />
                      <button
                        type="button"
                        className={`absolute right-1 top-1 rounded-md p-2 hover:bg-app-panel hover:text-brand-cream ${FOCUS_RING} ${favorites.includes(t.id) ? "text-brand-cream" : "text-app-muted"}`}
                        aria-label={`Favorita, ${t.nombre}`}
                        aria-pressed={favorites.includes(t.id)}
                        title={favorites.includes(t.id) ? "Quitar de favoritas" : "Añadir a favoritas"}
                        onClick={() => toggleFavorite(t.id)}
                      >
                        <Star size={16} fill={favorites.includes(t.id) ? "currentColor" : "none"} aria-hidden="true" />
                      </button>
                    </div>
                  ))}
                </div>
              </div>
            ))}
          </div>
        </section>
      </div>
    </div>
  );
}
