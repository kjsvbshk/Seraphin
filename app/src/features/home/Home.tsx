import { FileOutput, FileText, Images } from "lucide-react";
import { pickPdfs } from "../../ipc/native";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { useCapabilities } from "../capabilities/store";
import { FOCUS_RING } from "../../ui/focus";
import { useViewer } from "../viewer/store";
import { isPdfListScreen, useNav, type OfficeTarget } from "./nav";
import { CATEGORIAS, TOOLS, toolAvailable, type ToolDef } from "./tools";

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

function launch(tool: ToolDef) {
  const nav = useNav.getState();
  if (isPdfListScreen(tool.id)) {
    nav.go(tool.id);
    return;
  }
  switch (tool.id) {
    case "view-pdf":
      void openPdfDialog().catch(() => nav.setNotice("No se pudo abrir el selector de archivos."));
      break;
    case "images-to-pdf":
      nav.go("images-to-pdf");
      break;
    case "doc-to-pdf":
    case "sheet-to-pdf":
    case "slides-to-pdf":
    case "web-to-pdf":
      nav.go("to-pdf");
      break;
    case "pdf-to-word":
    case "pdf-to-excel":
    case "pdf-to-pptx":
      nav.setOfficeTarget(OFFICE_TARGET[tool.id] ?? "docx");
      nav.go("from-pdf");
      break;
    case "pdf-ocr":
      nav.go("ocr-pdf");
      break;
    case "pdf-to-jpg":
    case "pdf-to-png":
      nav.setImageFormat(tool.id === "pdf-to-jpg" ? "jpg" : "png");
      nav.go("pdf-to-images");
      break;
  }
}

function ToolCard({ tool }: { tool: ToolDef }) {
  const caps = useCapabilities((s) => s.caps);
  const base = `flex items-center justify-between gap-2 rounded-md border px-3 py-2 text-left text-sm ${FOCUS_RING}`;
  if (!toolAvailable(tool, caps)) {
    return (
      <button
        type="button"
        disabled
        className={`${base} cursor-not-allowed border-app-line bg-app-card text-app-muted opacity-70`}
      >
        <span className="truncate">{tool.nombre}</span>
        <span className="shrink-0 rounded-full border border-app-line px-1.5 py-0.5 text-[10px] uppercase tracking-[0.12em]">
          Pronto
        </span>
      </button>
    );
  }
  return (
    <button
      type="button"
      onClick={() => launch(tool)}
      className={`${base} border-app-line bg-app-card font-semibold text-app-text hover:border-brand-wine-hi focus-visible:border-brand-wine-hi`}
    >
      <span className="truncate">{tool.nombre}</span>
    </button>
  );
}

export function Home() {
  const go = useNav((s) => s.go);
  return (
    <div className="scroll-thin h-full overflow-y-auto p-6">
      <div className="mx-auto flex max-w-4xl flex-col gap-5">
        <section
          aria-label="Zona para soltar archivos"
          className="rounded-xl border-2 border-dashed border-app-line bg-app-panel px-6 py-10 text-center"
        >
          <FileText size={28} className="mx-auto mb-3 text-brand-cream-lo" aria-hidden="true" />
          <h1 className="font-display text-2xl font-extrabold tracking-[-0.035em]">
            Suelta tus archivos{" "}
            <span className="font-serif font-medium italic text-brand-cream">aquí</span>
          </h1>
          <p className="mt-1 text-sm text-app-muted">
            Los PDF se abren para leerlos y se pueden pasar a Word, Excel o PowerPoint (también los escaneados, con OCR); imágenes, documentos, hojas, presentaciones y páginas web se convierten en PDF. En «Organizar» puedes unir y dividir, y sacar, borrar, girar o reordenar páginas. También puedes proteger o desbloquear un PDF, aplanarlo, numerarlo, ponerle una marca de agua y comprimirlo; añadirle texto, imágenes, dibujos o tu firma, y recortar sus páginas, tachar lo que no debe verse, rellenar sus formularios y anotarlo. Todo se queda en tu equipo.
          </p>
          <div className="mt-4 flex justify-center gap-2">
            <Button variant="primary" onClick={() => launch(VIEW_PDF_TOOL)}>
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

        {CATEGORIAS.map((cat) => (
          <Card key={cat} title={cat}>
            <div className="grid grid-cols-[repeat(auto-fill,minmax(13rem,1fr))] gap-2">
              {TOOLS.filter((t) => t.categoria === cat).map((t) => (
                <ToolCard key={t.id} tool={t} />
              ))}
            </div>
          </Card>
        ))}
      </div>
    </div>
  );
}
