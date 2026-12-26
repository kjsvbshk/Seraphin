import { isSession } from "../session/store";
import { useEffect, useState } from "react";
import type { OutputTarget } from "../../ipc/types";
import { pickFolder, pickPdfs } from "../../ipc/native";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Segmented } from "../../ui/Segmented";
import { fileName, useNav } from "../home/nav";
import { runJob } from "../jobs/run";
import { PasswordPrompt } from "../viewer/PasswordPrompt";
import { ToolWorkspace, WorkspaceAction, WorkspaceStatus, useDocPreview } from "../workspace/Workspace";

type Mode = "pages" | "extract";
type Dpi = "96" | "150" | "300";

export function PdfToImages() {
  const pdf = useNav((s) => s.pdfForImages);
  const setPdf = useNav((s) => s.setPdfForImages);
  const format = useNav((s) => s.imageFormat);
  const setFormat = useNav((s) => s.setImageFormat);
  const setNotice = useNav((s) => s.setNotice);
  const [mode, setMode] = useState<Mode>("pages");
  const [dpi, setDpi] = useState<Dpi>("150");
  const [folder, setFolder] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** El PDF está protegido: se pide la contraseña (solo vive en este componente, nunca se registra). */
  const [needPassword, setNeedPassword] = useState(false);
  const [wrongPassword, setWrongPassword] = useState(false);

  // Otro PDF: se olvida lo que se sabía del anterior.
  useEffect(() => {
    setNeedPassword(false);
    setWrongPassword(false);
  }, [pdf]);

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
    const output: OutputTarget = folder ? { folder } : "next_to_input";
    const options: Record<string, unknown> = { to: format, mode };
    if (mode === "pages") options.dpi = Number(dpi);
    if (password) options.password = password;
    try {
      await runJob(
        { tool: "convert", inputs: [pdf], options, output },
        `PDF a ${format.toUpperCase()} · ${fileName(pdf)}`,
        () => {
          setNeedPassword(false);
          setWrongPassword(false);
        },
        (error) => {
          if (error.code === "password") {
            setWrongPassword(password !== undefined);
            setNeedPassword(true);
          }
        },
      );
      if (!isSession(pdf)) useNav.getState().openJobs();
    } catch (e) {
      setNotice(e instanceof Error ? e.message : "No se pudo iniciar la tarea.");
    } finally {
      setBusy(false);
    }
  };

  const preview = useDocPreview(pdf);

  if (pdf && needPassword) {
    return (
      <PasswordPrompt
        name={fileName(pdf)}
        error={wrongPassword ? "La contraseña no es correcta." : undefined}
        onSubmit={(pw) => convert(pw)}
        onCancel={() => setNeedPassword(false)}
      />
    );
  }

  return (
    <ToolWorkspace title="PDF a" accent="imagen" intro="Guarda cada página como imagen o saca las imágenes que contiene. El PDF no se modifica." doc={preview}>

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
              <p className="mb-1.5 text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">Qué obtener</p>
              <Segmented
                label="Qué obtener"
                value={mode}
                onChange={setMode}
                options={[
                  { value: "pages", label: "Páginas" },
                  { value: "extract", label: "Imágenes" },
                ]}
              />
            </div>
            <div>
              <p className="mb-1.5 text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">Formato</p>
              <Segmented
                label="Formato"
                value={format}
                onChange={setFormat}
                options={[
                  { value: "jpg", label: "JPG" },
                  { value: "png", label: "PNG" },
                ]}
              />
            </div>
            {mode === "pages" && (
              <div>
                <p className="mb-1.5 text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">Calidad</p>
                <Segmented
                  label="Calidad"
                  value={dpi}
                  onChange={setDpi}
                  options={[
                    { value: "96", label: "Pantalla (96 ppp)" },
                    { value: "150", label: "Normal (150 ppp)" },
                    { value: "300", label: "Alta (300 ppp)" },
                  ]}
                />
              </div>
            )}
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

        <WorkspaceAction>
          <Button variant="primary" disabled={!pdf || busy} onClick={() => void convert()}>
            Convertir
          </Button>
        </WorkspaceAction>
        <WorkspaceStatus>
          <p className="text-xs text-app-muted">{pdf ? "El resultado aparece en Tareas. El PDF no se modifica." : "Elige un PDF o suéltalo en la ventana."}</p>
        </WorkspaceStatus>
    </ToolWorkspace>
  );
}
