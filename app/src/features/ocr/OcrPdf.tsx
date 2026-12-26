import { isSession } from "../session/store";
import { CheckCircle2, CircleAlert } from "lucide-react";
import { useId, useState } from "react";
import { openPath, revealInFolder } from "../../ipc/client";
import { pickFolder, pickPdfs } from "../../ipc/native";
import type { OutputTarget } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { ocrReady, useCapabilities } from "../capabilities/store";
import { useSettings } from "../convert/settings";
import { fileName, useNav } from "../home/nav";
import { Progress } from "../jobs/Progress";
import { retry, runJob } from "../jobs/run";
import { useLatestJob } from "../jobs/useLatestJob";
import { LanguagePicker } from "./LanguagePicker";
import { effectiveLangs, errorText, useOcrLanguages } from "./store";
import { isProtected, OCR_PROTECTED, useTextStatus, withoutTextMessage } from "./useTextStatus";
import { ToolWorkspace, WorkspaceAction, WorkspaceStatus, useDocPreview } from "../workspace/Workspace";

const ALREADY_TEXT = "Este PDF ya tiene texto: no necesita OCR.";

/** Errores en los que repetir tal cual no arregla nada. */
const NO_RETRY = new Set(["unsupported", "password", "corrupt_pdf", "no_pages", "no_text_found", "engine_unavailable"]);

/** Otro PDF: se remonta la pantalla y se olvida lo que se sabía del anterior (resultado, estado). */
export function OcrPdf() {
  const pdf = useNav((s) => s.pdfForOcr);
  // La carpeta de salida no depende del PDF: vive fuera de lo que se remonta.
  const [folder, setFolder] = useState<string | null>(null);
  return <OcrPdfScreen key={pdf ?? ""} folder={folder} setFolder={setFolder} />;
}

function OcrPdfScreen({ folder, setFolder }: { folder: string | null; setFolder: (f: string | null) => void }) {
  const pdf = useNav((s) => s.pdfForOcr);
  const setPdf = useNav((s) => s.setPdfForOcr);
  const setNotice = useNav((s) => s.setNotice);
  const ocrLangs = useSettings((s) => s.ocrLangs);
  const setOcrLangs = useSettings((s) => s.setOcrLangs);
  const [jobId, setJobId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const available = ocrReady(useCapabilities((s) => s.caps?.engines));
  const status = useTextStatus(pdf);
  const job = useLatestJob(jobId);
  const unavailableId = useId();

  const fail = (e: unknown, fallback: string) => setNotice(e instanceof Error ? e.message : fallback);

  const choosePdf = async () => {
    try {
      const [first] = await pickPdfs(false);
      if (first) setPdf(first);
    } catch {
      setNotice("No se pudo abrir el selector de archivos.");
    }
  };

  const chooseFolder = async () => {
    try {
      const f = await pickFolder();
      if (f) setFolder(f);
    } catch {
      setNotice("No se pudo abrir el selector de carpetas.");
    }
  };

  const run = async () => {
    if (!pdf) return;
    setBusy(true);
    const output: OutputTarget = folder ? { folder } : "next_to_input";
    const langs = effectiveLangs(ocrLangs, useOcrLanguages.getState().languages);
    try {
      const id = await runJob(
        {
          tool: "convert",
          inputs: [pdf],
          options: { to: "pdf", ocr_langs: langs, timeout_sec: useSettings.getState().timeoutSec },
          output,
        },
        `PDF con OCR · ${fileName(pdf)}`,
      );
      setJobId(id);
      if (!isSession(pdf)) useNav.getState().openJobs();
    } catch (e) {
      fail(e, "No se pudo iniciar la tarea.");
    } finally {
      setBusy(false);
    }
  };

  const preview = useDocPreview(pdf);
  const running = job?.estado === "en-cola" || job?.estado === "en-curso";
  const first = job?.outputs[0];
  const failed = job?.estado === "error";
  const protectedPdf = isProtected(status);
  const hasText = !protectedPdf && status.kind === "ready" && status.withoutText === 0;
  const pending = withoutTextMessage(status);
  const blocked = !available || protectedPdf || hasText;

  return (
    <ToolWorkspace title="PDF con" accent="OCR" intro="Convierte un PDF escaneado en uno con texto que se puede buscar y seleccionar. Las páginas no se modifican y todo se queda en tu equipo." doc={preview}>

        <Card title="Archivo">
          <div className="flex items-center justify-between gap-3">
            <span className="min-w-0 truncate text-sm" title={pdf ?? undefined}>
              {pdf ? fileName(pdf) : <span className="text-app-muted">Suelta un PDF en la ventana o elígelo.</span>}
            </span>
            {!isSession(pdf) && <Button onClick={() => void choosePdf()}>Elegir PDF</Button>}
          </div>
          {pending && <p className="mt-2 text-xs text-brand-cream-lo">{pending}</p>}
          {hasText && <p className="mt-2 text-xs text-brand-cream-lo">{ALREADY_TEXT}</p>}
          {protectedPdf && (
            <p role="alert" className="mt-2 flex items-center gap-2 text-sm text-app-danger">
              <CircleAlert size={14} className="shrink-0" aria-hidden="true" />
              {OCR_PROTECTED}
            </p>
          )}
        </Card>

        <Card title="Opciones">
          <div className="grid gap-4">
            <LanguagePicker value={ocrLangs} onChange={setOcrLangs} />
            {!isSession(pdf) && <div className="flex items-center justify-between gap-3">
              <span className="min-w-0 truncate text-sm text-app-muted" title={folder ?? undefined}>
                {folder ? `Guardar en ${folder}` : "Guardar junto al PDF"}
              </span>
              <div className="flex shrink-0 gap-2">
                <Button size="sm" onClick={() => void chooseFolder()}>
                  Elegir carpeta…
                </Button>
                {folder && (
                  <Button size="sm" onClick={() => setFolder(null)}>
                    Junto al original
                  </Button>
                )}
              </div>
            </div>}
          </div>
        </Card>

        {job && (
          <Card title="Resultado">
            {running && <Progress job={job} verb="Leyendo" label="Progreso del OCR" />}

            {job.estado === "hecho" && first && (
              <div className="flex flex-col gap-2">
                <p className="flex items-center gap-2 text-sm text-app-text">
                  <CheckCircle2 size={14} className="shrink-0 text-brand-cream" aria-hidden="true" />
                  <span className="min-w-0 truncate" title={first}>
                    Listo · {fileName(first)}
                  </span>
                </p>
                {job.notices.map((n, i) => (
                  <p key={i} role="status" className="text-xs text-brand-cream-lo">
                    {n}
                  </p>
                ))}
                <div className="flex flex-wrap gap-2">
                  <Button variant="primary" onClick={() => openPath(first).catch((e: unknown) => fail(e, "No se pudo abrir el archivo."))}>
                    Abrir
                  </Button>
                  <Button onClick={() => revealInFolder(first).catch((e: unknown) => fail(e, "No se pudo mostrar la carpeta."))}>
                    Mostrar en carpeta
                  </Button>
                </div>
              </div>
            )}

            {failed && (
              <div className="flex flex-col gap-2">
                <p role="alert" className="flex items-center gap-2 text-sm text-app-danger">
                  <CircleAlert size={14} className="shrink-0" aria-hidden="true" />
                  {job.error ? errorText(job.error, "No se pudo completar la tarea.") : "No se pudo completar la tarea."}
                </p>
                {job.spec !== null && !NO_RETRY.has(job.error?.code ?? "") && (
                  <div className="flex flex-wrap gap-2">
                    <Button
                      onClick={() =>
                        void retry(job.id)
                          .then((id) => id && setJobId(id))
                          .catch((e: unknown) => fail(e, "No se pudo reintentar la tarea."))
                      }
                    >
                      Reintentar
                    </Button>
                  </div>
                )}
              </div>
            )}

            {job.estado === "cancelado" && <p className="text-sm text-app-muted">OCR cancelado.</p>}
          </Card>
        )}

        <WorkspaceAction>
          {!available && (
            <p id={unavailableId} className="text-xs text-app-muted">
              OCR no disponible
            </p>
          )}
          <Button
            variant="primary"
            aria-describedby={available ? undefined : unavailableId}
            disabled={!pdf || busy || running || blocked}
            onClick={() => void run()}
          >
            {isSession(pdf) ? "Aplicar OCR a la sesión" : "Hacer OCR"}
          </Button>
        </WorkspaceAction>
        <WorkspaceStatus>
          <p className="text-xs text-app-muted">{pdf ? "El original no se modifica." : "Elige un PDF o suéltalo en la ventana."}</p>
        </WorkspaceStatus>
    </ToolWorkspace>
  );
}
