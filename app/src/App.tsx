import { Compass, Files, FolderOpen, Home as HomeIcon, ListChecks, Settings as SettingsIcon, X } from "lucide-react";
import { useEffect, useState } from "react";
import { onFileDrop } from "./ipc/native";
import { Home, openPdfDialog } from "./features/home/Home";
import { SessionBar } from "./features/session/SessionBar";
import { resumeSession, useSession } from "./features/session/store";
import { MixedDropDialog } from "./features/home/MixedDropDialog";
import { handleDrop } from "./features/home/drop";
import { officeModeNotice } from "./features/convert/settings";
import { SettingsScreen } from "./features/convert/SettingsScreen";
import { FromPdf } from "./features/convert/FromPdf";
import { ToPdf } from "./features/convert/ToPdf";
import { OcrPdf } from "./features/ocr/OcrPdf";
import { MergeScreen } from "./features/organize/MergeScreen";
import { OrganizeScreen } from "./features/organize/OrganizeScreen";
import { PagesScreen } from "./features/organize/PagesScreen";
import { RotateScreen } from "./features/organize/RotateScreen";
import { SplitScreen } from "./features/organize/SplitScreen";
import { useCapabilities } from "./features/capabilities/store";
import { CompressScreen } from "./features/docops/CompressScreen";
import { FlattenScreen } from "./features/docops/FlattenScreen";
import { NumbersScreen } from "./features/docops/NumbersScreen";
import { ProtectScreen } from "./features/docops/ProtectScreen";
import { UnlockScreen } from "./features/docops/UnlockScreen";
import { WatermarkScreen } from "./features/docops/WatermarkScreen";
import { PdfAScreen } from "./features/docops/PdfAScreen";
import { CropScreen } from "./features/editor/CropScreen";
import { FormsScreen } from "./features/editor/FormsScreen";
import { RedactScreen } from "./features/editor/RedactScreen";
import { AnnotateScreen } from "./features/editor/AnnotateScreen";
import { EditScreen } from "./features/editor/EditScreen";
import { SignScreen } from "./features/editor/SignScreen";
import { DigitalSignScreen } from "./features/editor/DigitalSignScreen";
import { useNav } from "./features/home/nav";
import { settleStartup, useStartup } from "./features/splash/startup";
import { Tour, TourOffer } from "./features/tour/Tour";
import { useTour } from "./features/tour/store";
import { GENERAL, tourFor } from "./features/tour/tours";
import { ImagesToPdf } from "./features/images/ImagesToPdf";
import { PdfToImages } from "./features/images/PdfToImages";
import { JobsPanel } from "./features/jobs/JobsPanel";
import { ensureJobsListener } from "./features/jobs/run";
import { useJobs } from "./features/jobs/store";
import { Viewer } from "./features/viewer/Viewer";
import { listenOpenFiles } from "./features/viewer/openFiles";
import { useViewer } from "./features/viewer/store";
import { AppHeader, HeaderButton } from "./ui/AppHeader";
import { Button } from "./ui/Button";

// Solo en desarrollo: abrir un PDF desde la consola (`__spdf.getState().openPath("C:\\...")`).
if (import.meta.env.DEV) (window as unknown as { __spdf: typeof useViewer }).__spdf = useViewer;

function DropOverlay() {
  return (
    <div
      className="pointer-events-none fixed inset-0 z-50 flex items-center justify-center bg-app-bg/85 p-6"
      role="status"
    >
      <div className="flex h-full w-full items-center justify-center rounded-2xl border-2 border-dashed border-brand-wine-hi bg-app-panel/70">
        <p className="font-display text-2xl font-extrabold tracking-[-0.035em]">
          Suelta para <span className="font-serif font-medium italic text-brand-cream">empezar</span>
        </p>
      </div>
    </div>
  );
}

/** Aviso al pie de la pantalla: ocupa su propio sitio, así no tapa ningún botón. */
function Notice() {
  const notice = useNav((s) => s.notice);
  const setNotice = useNav((s) => s.setNotice);
  if (!notice) return null;
  return (
    <div role="alert" className="flex shrink-0 justify-center px-4 py-2">
      <div className="flex max-w-md items-center gap-3 rounded-lg border border-app-line bg-app-panel px-3 py-2 text-sm text-app-text">
        <span className="min-w-0 break-words">{notice}</span>
        <Button size="sm" aria-label="Cerrar aviso" onClick={() => setNotice(null)}>
          <X size={12} aria-hidden="true" />
        </Button>
      </div>
    </div>
  );
}

export default function App() {
  const screen = useNav((s) => s.screen);
  const go = useNav((s) => s.go);
  const jobsOpen = useNav((s) => s.jobsOpen);
  const toggleJobs = useNav((s) => s.toggleJobs);
  const setNotice = useNav((s) => s.setNotice);
  const tabCount = useViewer((s) => s.tabs.length);
  const hasTabs = tabCount > 0;
  const running = useJobs((s) => s.jobs.filter((j) => j.estado === "en-cola" || j.estado === "en-curso").length);
  const [dragging, setDragging] = useState(false);

  // Suscripción a las tareas y a soltar archivos, antes de que el usuario pueda lanzar nada.
  useEffect(() => {
    const jobs = ensureJobsListener().catch(() => setNotice("No se pudo escuchar el progreso de las tareas."));
    // Qué formatos y conversiones hay lo decide Rust; si falla, la interfaz usa sus valores por defecto.
    // Su respuesta confirma además que el lado Rust ya atiende comandos.
    const caps = useCapabilities.getState().load().catch(() => undefined);
    let off: (() => void) | undefined;
    let disposed = false;
    const drop = onFileDrop({
      onEnter: () => setDragging(true),
      onLeave: () => setDragging(false),
      onDrop: handleDrop,
    })
      .then((un) => {
        if (disposed) un();
        else off = un;
      })
      .catch(() => setNotice("No se pudo activar arrastrar y soltar."));
    // «Abrir con» / doble clic en un PDF / segunda instancia.
    let offOpen: (() => void) | undefined;
    const open = listenOpenFiles()
      .then((un) => {
        if (disposed) un();
        else offOpen = un;
      })
      .catch(() => setNotice("No se pudieron recibir los archivos para abrir."));
    // Si solo se recargó la interfaz, la sesión sigue abierta en Rust.
    void resumeSession();
    const office = officeModeNotice();
    if (office) setNotice(office);
    // La animación de inicio espera a que todo esto termine (bien o con aviso).
    void settleStartup([jobs, caps, drop, open]);
    return () => {
      disposed = true;
      off?.();
      offOpen?.();
    };
  }, [setNotice]);

  // Sin pestañas abiertas, el visor cede su lugar a Inicio.
  const office = useCapabilities((s) => s.caps?.engines.find((e) => e.id === "ms_office"));
  const session = useSession((s) => s.cursor);
  const sessionTool = useSession((s) => s.tool);
  const waiting = useSession((s) => s.waiting);
  const view = session ? sessionTool : screen === "viewer" && !hasTabs ? "home" : screen;
  const guide = tourFor(view);

  // La primera vez, con la interfaz ya a la vista y en Inicio, la guía general sale sola.
  const shown = useStartup((s) => s.shown);
  const [greeted, setGreeted] = useState(false);
  useEffect(() => {
    if (!shown || greeted) return;
    setGreeted(true);
    const tour = useTour.getState();
    if (view === "home" && !tour.seen.includes(GENERAL.id)) tour.start(GENERAL);
  }, [shown, greeted, view]);

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-app-bg text-app-text">
      <AppHeader
        actions={
          <>
            {!session && <>
            <HeaderButton aria-pressed={view === "home"} onClick={() => go("home")}>
              <HomeIcon size={16} aria-hidden="true" />
              Inicio
            </HeaderButton>
            {hasTabs && (
              <HeaderButton aria-pressed={view === "viewer"} onClick={() => go("viewer")}>
                <Files size={16} aria-hidden="true" />
                Documentos ({tabCount})
              </HeaderButton>
            )}
            <HeaderButton
              data-tour="app-open"
              onClick={() => void openPdfDialog().catch(() => setNotice("No se pudo abrir el selector de archivos."))}
            >
              <FolderOpen size={16} aria-hidden="true" />
              Abrir PDF
            </HeaderButton>
            {office && office.availability !== "disabled" && (
              <span className="text-xs text-brand-cream" title="Microsoft Office puede descargar contenido vinculado. Cambia el permiso en Ajustes.">
                Office permitido
              </span>
            )}
            <HeaderButton data-tour="app-settings" aria-pressed={view === "settings"} onClick={() => go("settings")}>
              <SettingsIcon size={16} aria-hidden="true" />
              Ajustes
            </HeaderButton>
            </>}
            <HeaderButton data-tour="app-jobs" aria-pressed={jobsOpen} aria-controls="jobs-panel" onClick={toggleJobs}>
              <ListChecks size={16} aria-hidden="true" />
              Tareas{running > 0 ? ` (${running})` : ""}
            </HeaderButton>
            <HeaderButton
              data-tour="app-guide"
              disabled={!guide}
              title={guide ? `Guía de ${guide.name}` : "Esta pantalla no tiene guía"}
              onClick={() => guide && useTour.getState().start(guide)}
            >
              <Compass size={16} aria-hidden="true" />
              Guía
            </HeaderButton>
          </>
        }
      />
      {session && <SessionBar />}
      <div className="flex min-h-0 flex-1">
        <div className="flex min-h-0 min-w-0 flex-1 flex-col">
          <main key={session?.revision} inert={waiting} className="min-h-0 flex-1">
            {view === "home" && <Home />}
            {view === "viewer" && <Viewer />}
            {view === "images-to-pdf" && <ImagesToPdf />}
            {view === "pdf-to-images" && <PdfToImages />}
            {view === "from-pdf" && <FromPdf />}
            {view === "ocr-pdf" && <OcrPdf />}
            {view === "to-pdf" && <ToPdf />}
            {view === "merge" && <MergeScreen />}
            {view === "split" && <SplitScreen />}
            {view === "extract-pages" && <PagesScreen key="extract" mode="extract" />}
            {view === "delete-pages" && <PagesScreen key="delete" mode="delete" />}
            {view === "rotate" && <RotateScreen />}
            {view === "organize" && <OrganizeScreen />}
            {view === "protect" && <ProtectScreen />}
            {view === "unlock" && <UnlockScreen />}
            {view === "flatten" && <FlattenScreen />}
            {view === "compress" && <CompressScreen />}
            {view === "page-numbers" && <NumbersScreen />}
            {view === "watermark" && <WatermarkScreen />}
            {view === "crop" && <CropScreen />}
            {view === "forms" && <FormsScreen />}
            {view === "redact" && <RedactScreen />}
            {view === "annotate" && <AnnotateScreen />}
            {view === "edit" && <EditScreen />}
            {view === "sign" && <SignScreen />}
            {view === "digital-sign" && <DigitalSignScreen />}
            {view === "pdf-to-pdfa" && <PdfAScreen />}
            {view === "settings" && <SettingsScreen />}
          </main>
          <Notice />
        </div>
        {jobsOpen && <JobsPanel />}
      </div>
      {guide && guide.id !== GENERAL.id && <TourOffer key={guide.id} tour={guide} />}
      <Tour />
      <MixedDropDialog />
      {dragging && <DropOverlay />}
    </div>
  );
}
