import { useEffect, useState, type AnimationEvent } from "react";
import "./SplashScreen.css";

/** Si el WebView no avisa del final de una animación, el telón no se queda puesto. */
const INTRO_FALLBACK_MS = 5_000;
const EXIT_FALLBACK_MS = 1_200;

interface Props {
  /** Estado real del arranque: el telón no se levanta hasta que sea `true`. */
  ready: boolean;
  /** El telón terminó de desvanecerse: se puede desmontar. */
  onDone: () => void;
}

/**
 * Animación de inicio. Los tiempos viven en `SplashScreen.css`: la raíz lleva una animación
 * «reloj» (`splash-timeline`) y, al salir, `splash-exit`; sus finales marcan las fases.
 * La salida solo empieza cuando la secuencia terminó **y** la app está lista.
 */
export function SplashScreen({ ready, onDone }: Props) {
  const [introDone, setIntroDone] = useState(false);
  const exiting = introDone && ready;

  useEffect(() => {
    if (introDone) return;
    const t = setTimeout(() => setIntroDone(true), INTRO_FALLBACK_MS);
    return () => clearTimeout(t);
  }, [introDone]);

  useEffect(() => {
    if (!exiting) return;
    const t = setTimeout(onDone, EXIT_FALLBACK_MS);
    return () => clearTimeout(t);
  }, [exiting, onDone]);

  // Solo cuentan las animaciones de la raíz (reloj y salida), no las de sus hijos.
  function onAnimationEnd(e: AnimationEvent<HTMLDivElement>) {
    if (e.target !== e.currentTarget) return;
    if (exiting) onDone();
    else setIntroDone(true);
  }

  return (
    <div
      className={exiting ? "splash splash--exit" : "splash"}
      role="status"
      aria-label="Iniciando Seraphin PDF"
      onAnimationEnd={onAnimationEnd}
    >
      <div className="splash__bg" />
      <div className="splash__vignette" />
      <div className="splash__stage">
        <div className="splash__emblem">
          {/* Isotipo original (`public/favicon.svg`): los mismos elementos y atributos, sin agrupar. */}
          <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" aria-hidden="true">
            <rect width="32" height="32" rx="7" fill="#722f38" />
            <path
              fill="#efdfbb"
              d="M12.4 15.2C9.8 12.8 6.7 10.6 3.1 10.1c1.1 2.1 2.5 3.8 4.3 5.1-1.8-.2-3.7-.1-5.3.4 1.8 1.5 3.7 2.3 5.8 2.5-1.3.4-2.6 1-3.7 1.9 2.5.7 5 .1 7-1.6.5-.5.9-1 1.2-1.5Z"
            />
            <path
              fill="#efdfbb"
              d="M19.6 15.2c2.6-2.4 5.7-4.6 9.3-5.1-1.1 2.1-2.5 3.8-4.3 5.1 1.8-.2 3.7-.1 5.3.4-1.8 1.5-3.7 2.3-5.8 2.5 1.3.4 2.6 1 3.7 1.9-2.5.7-5 .1-7-1.6-.5-.5-.9-1-1.2-1.5Z"
            />
            <path
              fill="#efdfbb"
              d="M5.9 16c3.1-4 6.6-5.9 10.1-5.9s7 1.9 10.1 5.9c-3.1 4-6.6 5.9-10.1 5.9S9 20 5.9 16Z"
            />
            <circle cx="16" cy="16" r="4.5" fill="#722f38" />
            <circle cx="16" cy="16" r="2.2" fill="#efdfbb" />
            <circle cx="16.8" cy="15.2" r="0.8" fill="#722f38" />
            <path fill="#efdfbb" d="m16 3.3.55 1.65 1.65.55-1.65.55L16 7.7l-.55-1.65-1.65-.55 1.65-.55Z" />
            <path fill="#efdfbb" d="m16 24.3.45 1.35 1.35.45-1.35.45L16 27.9l-.45-1.35-1.35-.45 1.35-.45Z" />
          </svg>
          {/* Luz ambiental y borde de luz: capas aparte; aclaran el vino y no alteran el marfil. */}
          <div className="splash__aura" />
          <div className="splash__rim" />
        </div>
        <p className="splash__wordmark">
          <span className="splash__wordmark-text">SERAPHIN</span>
        </p>
        <p className="splash__tagline">A NEW EXPERIENCE BEGINS</p>
        <p className="splash__status" aria-live="polite">
          {introDone && !ready ? "Preparando…" : ""}
        </p>
      </div>
    </div>
  );
}
