import { isSession } from "../session/store";
import { CheckCircle2, CircleAlert } from "lucide-react";
import { useState } from "react";
import { openPath, revealInFolder } from "../../ipc/client";
import { pickFolder, pickPdfs } from "../../ipc/native";
import type { OutputTarget, SpErrorPayload } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Segmented } from "../../ui/Segmented";
import { Switch } from "../../ui/Switch";
import { ocrReady, useCapabilities } from "../capabilities/store";
import { fileName, useNav, type OfficeTarget } from "../home/nav";
import { Progress } from "../jobs/Progress";
import { retry, retryWith, retryWithOptions, runJob } from "../jobs/run";
import { useLatestJob } from "../jobs/useLatestJob";
import { LanguagePicker } from "../ocr/LanguagePicker";
import { effectiveLangs, errorText, useOcrLanguages } from "../ocr/store";
import { isProtected, OCR_PROTECTED, useTextStatus, withoutTextMessage } from "../ocr/useTextStatus";
import { PasswordPrompt } from "../viewer/PasswordPrompt";
import { useSettings } from "./settings";
import { ToolWorkspace, WorkspaceAction, WorkspaceStatus, useDocPreview } from "../workspace/Workspace";

const NOMBRE: Record<OfficeTarget, string> = { docx: "Word", xlsx: "Excel", pptx: "PowerPoint" };

/** ¿Word está listo para convertir PDF → Word? Sin capacidades cargadas se asume que no. */
function wordReady(engines: { id: string; availability: string }[] | undefined): boolean {
  return engines?.some((e) => e.id === "ms_office" && e.availability === "ready") ?? false;
}

/** ¿El fallo se arregla pidiendo la contraseña? Word rechaza los PDF cifrados sin admitir ninguna. */
function asksPassword(error: SpErrorPayload): boolean {
  return error.code === "password" && error.engine !== "ms_office";
}

interface FolderProps {
  folder: string | null;
  setFolder: (folder: string | null) => void;
}

/** Otro PDF: se remonta la pantalla y se olvida lo que se sabía del anterior (resultado, contraseña). */
export function FromPdf() {
  const pdf = useNav((s) => s.pdfForOffice);
  // La carpeta de salida no depende del PDF: vive fuera de lo que se remonta.
  const [folder, setFolder] = useState<string | null>(null);
  return <FromPdfScreen key={pdf ?? ""} folder={folder} setFolder={setFolder} />;
}

function FromPdfScreen({ folder, setFolder }: FolderProps) {
  const pdf = useNav((s) => s.pdfForOffice);
  const setPdf = useNav((s) => s.setPdfForOffice);
  const target = useNav((s) => s.officeTarget);
  const setTarget = useNav((s) => s.setOfficeTarget);
  const setNotice = useNav((s) => s.setNotice);
  const engines = useCapabilities((s) => s.caps?.engines);
  const ocrLangs = useSettings((s) => s.ocrLangs);
  const setOcrLangs = useSettings((s) => s.setOcrLangs);
  const ocrAvailable = ocrReady(engines);
  const status = useTextStatus(pdf);
  /** Lo que eligió el usuario con el interruptor; `null` mientras no lo toque, y entonces manda el análisis. */
  const [ocrChoice, setOcrChoice] = useState<boolean | null>(null);
  const [jobId, setJobId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** El PDF está protegido: se pide la contraseña (solo vive en este componente, nunca se registra). */
  const [needPassword, setNeedPassword] = useState(false);
  const job = useLatestJob(jobId);
  const pendingText = withoutTextMessage(status);
  // Protegido (aunque solo sea con contraseña de propietario): el OCR lo rechaza, así que va apagado.
  const protectedPdf = isProtected(status);
  const useOcr = ocrAvailable && !protectedPdf && (ocrChoice ?? (status.kind === "ready" && status.withoutText > 0));
  // Sin saber aún si hace falta OCR, convertir ahora lo saltaría sin avisar.
  const analyzing = pdf !== null && ocrAvailable && ocrChoice === null && status.kind === "loading";
  const ocrHint = !ocrAvailable ? "OCR no disponible" : protectedPdf ? "Apagado: PDF protegido" : undefined;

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

  const convert = async (password?: string) => {
    if (!pdf) return;
    setBusy(true);
    // El diálogo se cierra al enviar; solo vuelve a abrirse si el fallo es de contraseña.
    setNeedPassword(false);
    const output: OutputTarget = folder ? { folder } : "next_to_input";
    // Siempre «auto»: el motor global de Ajustes (p. ej. Word) saltaría el motor de Seraphin.
    // Word solo entra por el reintento explícito.
    const options: Record<string, unknown> = {
      to: target,
      engine_mode: "auto",
      timeout_sec: useSettings.getState().timeoutSec,
    };
    if (useOcr) {
      options.ocr = true;
      options.ocr_langs = effectiveLangs(ocrLangs, useOcrLanguages.getState().languages);
    }
    if (password) options.password = password;
    try {
      const id = await runJob(
        { tool: "convert", inputs: [pdf], options, output },
        `PDF a ${NOMBRE[target]} · ${fileName(pdf)}`,
        undefined,
        (error) => {
          if (asksPassword(error)) setNeedPassword(true);
        },
      );
      setJobId(id);
      if (!isSession(pdf)) useNav.getState().openJobs();
    } catch (e) {
      fail(e, "No se pudo iniciar la tarea.");
    } finally {
      setBusy(false);
    }
  };

  const reenviar = (run: () => Promise<string | null>) => {
    run()
      .then((id) => {
        if (id) setJobId(id);
      })
      .catch((e: unknown) => fail(e, "No se pudo reintentar la tarea."));
  };

  const preview = useDocPreview(pdf);

  if (pdf && needPassword) {
    return (
      <PasswordPrompt
        name={fileName(pdf)}
        // Según lo que llevó la tarea que falló: un reintento desde Tareas va sin contraseña.
        error={job?.usedPassword ? "La contraseña no es correcta." : undefined}
        onSubmit={(pw) => convert(pw)}
        onCancel={() => setNeedPassword(false)}
      />
    );
  }

  const running = job?.estado === "en-cola" || job?.estado === "en-curso";
  const first = job?.outputs[0];
  const sent = job?.spec?.options as { engine_mode?: unknown; ocr?: unknown } | undefined;
  const usedWord = sent?.engine_mode === "ms_office";
  const usedOcr = sent?.ocr === true;
  // Con contraseña no hay Word: no se conserva para reenviarla y Word no abre PDF protegidos.
  // Word tampoco hace OCR: si se pidió, repetir con Word perdería lo leído.
  const canWord = target === "docx" && wordReady(engines) && !usedWord && !usedOcr && !job?.usedPassword;
  const failed = job?.estado === "error" && !(job.error && asksPassword(job.error));
  // Xlsx/Pptx con avisos de calidad no ofrecen reintento (repetir con el mismo motor daría lo mismo);
  // solo Word, que es otro motor, se ofrece en ese caso (ver «Reintentar con Word» más abajo).
  // Sin texto (escaneado, o el OCR no encontró nada) no sirve repetir.
  const noText = job?.error?.code === "no_text" || job?.error?.code === "no_text_found";
  const canRetry = failed && job.spec !== null && !noText;
  // El PDF no tiene texto y no se probó el OCR: es lo que lo arregla.
  // Con contraseña o protegido no hay OCR posible.
  const canOcrRetry =
    failed && job.spec !== null && job.error?.code === "no_text" && !usedOcr && ocrAvailable && !job.usedPassword && !protectedPdf;
  // Repetir tal cual no sirve si Word rechazó un PDF cifrado, ni si se envió con contraseña (no se
  // conserva: para eso está «Convertir»).
  const sameAgain = job?.error?.code !== "password" && !job?.usedPassword;

  return (
    <ToolWorkspace title="Desde" accent="PDF" intro="Pasa un PDF a Word, Excel o PowerPoint. El PDF no se modifica." doc={preview}>

        <Card title="Archivo">
          <div className="flex items-center justify-between gap-3">
            <span className="min-w-0 truncate text-sm" title={pdf ?? undefined}>
              {pdf ? fileName(pdf) : <span className="text-app-muted">Suelta un PDF en la ventana o elígelo.</span>}
            </span>
            {!isSession(pdf) && <Button onClick={() => void choosePdf()}>Elegir PDF</Button>}
          </div>
        </Card>

        <Card title="Opciones">
          <div className="grid gap-4">
            <div>
              <p className="mb-1.5 text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">Convertir a</p>
              <Segmented
                label="Convertir a"
                value={target}
                onChange={setTarget}
                options={[
                  { value: "docx", label: "Word" },
                  { value: "xlsx", label: "Excel" },
                  { value: "pptx", label: "PowerPoint" },
                ]}
              />
            </div>
            <div className="flex items-center justify-between gap-3">
              <span className="text-sm">Usar OCR</span>
              <Switch
                label="Usar OCR"
                checked={useOcr}
                onChange={setOcrChoice}
                disabled={!ocrAvailable || protectedPdf}
                hint={ocrHint}
              />
            </div>
            {pendingText && <p className="-mt-2 text-xs text-brand-cream-lo">{pendingText}</p>}
            {ocrAvailable && protectedPdf && <p className="-mt-2 text-xs text-brand-cream-lo">{OCR_PROTECTED}</p>}
            {useOcr && <LanguagePicker value={ocrLangs} onChange={setOcrLangs} />}
            <div className="flex items-center justify-between gap-3">
              <span className="min-w-0 truncate text-sm text-app-muted" title={folder ?? undefined}>
                {folder ? `Guardar en ${folder}` : isSession(pdf) ? "Elegir carpeta al exportar" : "Guardar junto al PDF"}
              </span>
              <div className="flex shrink-0 gap-2">
                <Button size="sm" onClick={() => void chooseFolder()}>
                  Elegir carpeta…
                </Button>
                {folder && (
                  <Button size="sm" onClick={() => setFolder(null)}>
                    {isSession(pdf) ? "Preguntar al exportar" : "Junto al original"}
                  </Button>
                )}
              </div>
            </div>
          </div>
        </Card>

        {job && (
          <Card title="Resultado">
            {running && <Progress job={job} />}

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
                  {canWord && job.notices.length > 0 && (
                    <Button onClick={() => reenviar(() => retryWith(job.id, "ms_office"))}>Reintentar con Word</Button>
                  )}
                </div>
              </div>
            )}

            {failed && (
              <div className="flex flex-col gap-2">
                <p role="alert" className="flex items-center gap-2 text-sm text-app-danger">
                  <CircleAlert size={14} className="shrink-0" aria-hidden="true" />
                  {job.error ? errorText(job.error, "No se pudo completar la tarea.") : "No se pudo completar la tarea."}
                </p>
                {canOcrRetry && (
                  <div className="flex flex-wrap gap-2">
                    <Button
                      variant="primary"
                      onClick={() =>
                        reenviar(() =>
                          retryWithOptions(job.id, {
                            ocr: true,
                            ocr_langs: effectiveLangs(ocrLangs, useOcrLanguages.getState().languages),
                          }),
                        )
                      }
                    >
                      Reintentar con OCR
                    </Button>
                  </div>
                )}
                {canRetry && (
                  <div className="flex flex-wrap gap-2">
                    {canWord && (
                      <Button variant="primary" onClick={() => reenviar(() => retryWith(job.id, "ms_office"))}>
                        Reintentar con Word
                      </Button>
                    )}
                    {usedWord && target === "docx" && (
                      <Button variant="primary" onClick={() => reenviar(() => retryWith(job.id, "auto"))}>
                        Reintentar con el motor de Seraphin
                      </Button>
                    )}
                    {sameAgain && <Button onClick={() => reenviar(() => retry(job.id))}>Reintentar</Button>}
                  </div>
                )}
              </div>
            )}

            {job.estado === "cancelado" && <p className="text-sm text-app-muted">Conversión cancelada.</p>}
          </Card>
        )}

        <WorkspaceAction>
          <Button variant="primary" disabled={!pdf || busy || running || analyzing} onClick={() => void convert()}>
            {analyzing ? "Analizando…" : "Convertir"}
          </Button>
        </WorkspaceAction>
        <WorkspaceStatus>
          <p className="text-xs text-app-muted">{pdf ? "El PDF no se modifica." : "Elige un PDF o suéltalo en la ventana."}</p>
        </WorkspaceStatus>
    </ToolWorkspace>
  );
}
