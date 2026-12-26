// Inspección de la animación de inicio, fuera de la app (`splash-preview.html`, solo desarrollo):
// reproducirla, congelarla en un instante y probar la espera y la salida. No necesita Tauri.
import React, { useCallback, useEffect, useRef, useState } from "react";
import ReactDOM from "react-dom/client";
import { AppHeader } from "../../ui/AppHeader";
import { Button } from "../../ui/Button";
import { SplashScreen } from "./SplashScreen";
import "../../styles/tokens.css";

/** Instantes clave de la secuencia (ms), los de la cabecera de `SplashScreen.css`. */
const MARKS = [0, 300, 700, 1100, 1600, 1850, 2100, 2400, 2800];
const TOTAL_MS = 3000;

function Preview() {
  const stage = useRef<HTMLDivElement>(null);
  const [run, setRun] = useState(0);
  const [ready, setReady] = useState(false);
  const [finished, setFinished] = useState(false);
  const [frozenAt, setFrozenAt] = useState<number | null>(null);

  /** Pausa todas las animaciones del telón y las lleva al instante `ms`. */
  const freeze = useCallback((ms: number) => {
    for (const a of stage.current?.getAnimations({ subtree: true }) ?? []) {
      a.pause();
      a.currentTime = ms;
    }
    setFrozenAt(ms);
  }, []);

  const replay = useCallback((isReady: boolean) => {
    setFrozenAt(null);
    setFinished(false);
    setReady(isReady);
    setRun((n) => n + 1);
  }, []);

  // Con `?t=1200` en la dirección, arranca congelada en ese instante.
  useEffect(() => {
    const t = new URLSearchParams(location.search).get("t");
    if (t !== null && Number.isFinite(Number(t))) freeze(Number(t));
  }, [freeze]);

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-app-bg text-app-text">
      {/* `transform` hace que el telón (fixed) se ajuste a este marco y no a la ventana. */}
      <div ref={stage} className={"relative min-h-0 flex-1 overflow-hidden" + (frozenAt === null ? "" : " preview-frozen")} style={{ transform: "translateZ(0)" }}>
        {/* Congelada, el aviso de espera (que sale por tiempo real) no pinta nada. */}
        <style>{".preview-frozen .splash__status { visibility: hidden; }"}</style>
        <AppHeader />
        <p className="flex h-full items-center justify-center text-sm text-app-muted">
          Aquí aparece la interfaz al terminar la salida.
        </p>
        {!finished && <SplashScreen key={run} ready={ready} onDone={() => setFinished(true)} />}
      </div>
      <div className="flex flex-wrap items-center gap-2 border-t border-app-line bg-app-panel px-4 py-2">
        <Button size="sm" variant="primary" onClick={() => replay(true)}>
          Reproducir
        </Button>
        <Button size="sm" onClick={() => replay(false)}>
          Reproducir sin terminar de cargar
        </Button>
        <div className="mx-1 h-6 w-px bg-app-line" />
        <span className="text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">Congelar en</span>
        {MARKS.map((ms) => (
          <Button key={ms} size="sm" aria-pressed={frozenAt === ms} onClick={() => freeze(ms)}>
            {(ms / 1000).toFixed(2)} s
          </Button>
        ))}
        <input
          type="range"
          min={0}
          max={TOTAL_MS}
          step={10}
          value={frozenAt ?? 0}
          onChange={(e) => freeze(Number(e.target.value))}
          aria-label="Instante de la animación"
          className="h-1.5 min-w-40 flex-1 accent-brand-wine-hi"
        />
        <span className="w-14 text-right text-xs tabular-nums text-app-muted">
          {frozenAt === null ? "—" : `${(frozenAt / 1000).toFixed(2)} s`}
        </span>
      </div>
    </div>
  );
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Preview />
  </React.StrictMode>,
);
