/**
 * La guía: oscurece la pantalla, deja a la vista la zona de la que habla y pone al lado un cuadro
 * con el texto. El hueco y el cuadro se deslizan de un paso al siguiente; si el sistema pide
 * menos movimiento, cambian sin animación.
 */

import { Compass, X } from "lucide-react";
import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { Button } from "../../ui/Button";
import { FOCUS_RING } from "../../ui/focus";
import { selectorOf, useTour } from "./store";
import type { TourDef } from "./tours";

interface Box {
  top: number;
  left: number;
  width: number;
  height: number;
}

/** Aire entre la zona y el borde del hueco. */
const PAD = 6;
/** Separación entre el hueco y el cuadro. */
const GAP = 12;
/** Margen del cuadro con los bordes de la ventana. */
const EDGE = 12;
const CARD_WIDTH = 340;
const MOVE = "transition-[top,left,width,height] duration-300 ease-out motion-reduce:transition-none";

function viewport(): [number, number] {
  return [window.innerWidth || 1024, window.innerHeight || 768];
}

/** Dónde va el cuadro: debajo de la zona si cabe; si no, encima, a un lado o en una esquina. */
function place(spot: Box | null, cardHeight: number): { top: number; left: number } {
  const [vw, vh] = viewport();
  const width = Math.min(CARD_WIDTH, vw - 2 * EDGE);
  const clampX = (x: number) => Math.min(Math.max(EDGE, x), Math.max(EDGE, vw - width - EDGE));
  const clampY = (y: number) => Math.min(Math.max(EDGE, y), Math.max(EDGE, vh - cardHeight - EDGE));
  if (!spot) return { top: clampY((vh - cardHeight) / 2), left: clampX((vw - width) / 2) };
  const centered = clampX(spot.left + spot.width / 2 - width / 2);
  const bottom = spot.top + spot.height;
  const right = spot.left + spot.width;
  if (bottom + GAP + cardHeight <= vh - EDGE) return { top: bottom + GAP, left: centered };
  if (spot.top - GAP - cardHeight >= EDGE) return { top: spot.top - GAP - cardHeight, left: centered };
  const beside = clampY(spot.top + spot.height / 2 - cardHeight / 2);
  if (right + GAP + width <= vw - EDGE) return { top: beside, left: right + GAP };
  if (spot.left - GAP - width >= EDGE) return { top: beside, left: spot.left - GAP - width };
  // La zona ocupa casi toda la ventana: el cuadro va dentro, en la esquina de abajo.
  return { top: clampY(vh), left: clampX(vw) };
}

function Overlay() {
  const tour = useTour((s) => s.tour);
  const index = useTour((s) => s.index);
  const titleId = useId();
  const textId = useId();
  const card = useRef<HTMLDivElement>(null);
  const [spot, setSpot] = useState<Box | null>(null);
  const [cardHeight, setCardHeight] = useState(190);
  const step = tour?.steps[index];
  const target = step?.target;

  // El foco entra en el cuadro y, al cerrar, vuelve a donde estaba.
  useEffect(() => {
    const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    card.current?.querySelector<HTMLElement>("[data-primary]")?.focus();
    return () => before?.focus();
  }, []);

  useLayoutEffect(() => {
    const el = target ? document.querySelector<HTMLElement>(selectorOf(target)) : null;
    el?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    const measure = () => {
      if (!el) {
        setSpot(null);
        return;
      }
      const r = el.getBoundingClientRect();
      setSpot({ top: r.top - PAD, left: r.left - PAD, width: r.width + 2 * PAD, height: r.height + 2 * PAD });
    };
    measure();
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, [target, index]);

  useLayoutEffect(() => {
    const h = card.current?.offsetHeight;
    if (h && h !== cardHeight) setCardHeight(h);
  }, [index, cardHeight]);

  if (!tour || !step) return null;
  const { next, prev, stop } = useTour.getState();
  const last = index === tour.steps.length - 1;
  const [vw, vh] = viewport();
  // Sin zona, el hueco se cierra en el centro: toda la pantalla queda en penumbra.
  const hole: Box = spot ?? { top: vh / 2, left: vw / 2, width: 0, height: 0 };
  const at = place(spot, cardHeight);

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      stop();
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      next();
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      prev();
    } else if (e.key === "Tab") {
      // El foco no sale del cuadro.
      const list = [...(card.current?.querySelectorAll<HTMLElement>("button:not([disabled])") ?? [])];
      if (!list.length) return;
      e.preventDefault();
      const i = list.indexOf(document.activeElement as HTMLElement);
      list[(i + (e.shiftKey ? -1 : 1) + list.length) % list.length].focus();
    }
  };

  return (
    <div className="fixed inset-0 z-[60]">
      {/* Nada de lo de debajo responde mientras dura la guía. */}
      <div aria-hidden="true" className="absolute inset-0" />
      <div
        aria-hidden="true"
        data-tour-spot=""
        className={`pointer-events-none fixed rounded-lg border-2 border-brand-wine-hi shadow-[0_0_0_9999px] shadow-app-bg/80 ${MOVE} ${spot ? "" : "border-transparent"}`}
        style={{ top: hole.top, left: hole.left, width: hole.width, height: hole.height }}
      />
      <div
        ref={card}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={textId}
        onKeyDown={onKey}
        className={`fixed rounded-lg border border-app-line bg-app-panel p-4 shadow-xl ${MOVE}`}
        style={{ top: at.top, left: at.left, width: Math.min(CARD_WIDTH, vw - 2 * EDGE) }}
      >
        <div className="flex items-start justify-between gap-3">
          <p className="text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">
            Guía · {tour.name}
          </p>
          <button
            type="button"
            aria-label="Saltar guía"
            title="Saltar guía (Esc)"
            onClick={stop}
            className={`-mr-1 -mt-1 rounded border border-transparent p-1 text-app-muted hover:border-app-line hover:text-app-text ${FOCUS_RING}`}
          >
            <X size={14} aria-hidden="true" />
          </button>
        </div>
        <div aria-live="polite">
          <h2 id={titleId} className="mt-1 font-display text-base font-extrabold tracking-[-0.02em] text-brand-cream">
            {step.title}
          </h2>
          <p id={textId} className="mt-1.5 text-sm leading-relaxed text-app-text">
            {step.text}
          </p>
        </div>
        <div className="mt-4 flex items-center justify-between gap-3">
          <span className="text-xs tabular-nums text-app-muted">
            Paso {index + 1} de {tour.steps.length}
          </span>
          <div className="flex gap-2">
            <Button disabled={index === 0} onClick={prev}>
              Anterior
            </Button>
            <Button data-primary="" variant="primary" onClick={next}>
              {last ? "Terminar" : "Siguiente"}
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}

/** La guía en marcha, si la hay. Se monta una vez, en la raíz de la app. */
export function Tour() {
  const id = useTour((s) => s.tour?.id);
  return id ? <Overlay key={id} /> : null;
}

/** Aviso discreto: la primera vez en una herramienta, ofrece su guía. No tapa nada ni roba el foco. */
export function TourOffer({ tour }: { tour: TourDef }) {
  const seen = useTour((s) => s.seen.includes(tour.id));
  const running = useTour((s) => s.tour !== null);
  if (seen || running) return null;
  return (
    <aside
      aria-label="Guía disponible"
      className="fixed bottom-12 left-1/2 z-40 flex max-w-md -translate-x-1/2 items-center gap-3 rounded-lg border border-app-line bg-app-panel px-3 py-2 shadow-xl"
    >
      <Compass size={16} aria-hidden="true" className="shrink-0 text-brand-cream" />
      <p className="min-w-0 text-xs text-app-text">
        ¿Primera vez en <span className="font-semibold">{tour.name}</span>? Te lo enseño en un momento.
      </p>
      <div className="flex shrink-0 gap-1.5">
        <Button size="sm" variant="primary" onClick={() => useTour.getState().start(tour)}>
          Ver la guía
        </Button>
        <Button size="sm" onClick={() => useTour.getState().dismiss(tour.id)}>
          Ahora no
        </Button>
      </div>
    </aside>
  );
}
