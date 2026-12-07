/**
 * La foto de una firma hecha en papel: Rust le quita el fondo y aquí solo se eligen los ajustes
 * y se enseña el resultado. Con «Limpiar el fondo» apagado, la imagen va tal cual.
 */

import { useEffect, useId, useRef, useState } from "react";
import { cleanSignaturePhoto } from "../../ipc/client";
import { Segmented } from "../../ui/Segmented";
import { Labelled } from "../docops/parts";
import { errorText } from "../ocr/store";
import { Check } from "./fields";
import { PAPER, type SignatureImage } from "./signature";
import { chooseStamp, type Stamp } from "./store";

type PhotoInk = "original" | "black" | "blue";
/** Lo que se espera a que el control de sensibilidad se quede quieto. */
const SETTLE_MS = 200;

export function PhotoSignature({
  path,
  stamp,
  onUse,
}: {
  /** La foto elegida del disco. */
  path: string;
  stamp: Stamp | null;
  /** La firma ya limpia pasa a ser la que se coloca. */
  onUse: (image: SignatureImage) => void;
}) {
  const [clean, setClean] = useState(true);
  const [sensitivity, setSensitivity] = useState(50);
  const [ink, setInk] = useState<PhotoInk>("original");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const sensitivityId = useId();
  /** Hay un ajuste cambiado a mano que todavía no se ha aplicado. */
  const changed = useRef(false);
  const use = useRef(onUse);
  use.current = onUse;

  /** La elegida es la imagen del disco, sin tocar. */
  const raw = stamp?.path === path;

  useEffect(() => {
    if (!clean) {
      setProblem(null);
      // Solo si se acaba de apagar: al volver a esta pestaña no se toca la firma elegida.
      if (!raw && changed.current) void chooseStamp(path);
      changed.current = false;
      return;
    }
    // Se limpia la imagen recién elegida o lo que se acaba de ajustar; nunca por volver aquí
    // con otra firma ya elegida.
    if (!raw && !changed.current) return;
    const first = raw;
    let stale = false;
    const timer = window.setTimeout(
      () => {
        setBusy(true);
        cleanSignaturePhoto(path, sensitivity, ink)
          .then((photo) => {
            if (stale) return;
            changed.current = false;
            setBusy(false);
            setProblem(null);
            use.current({ dataUrl: photo.data_url, width: photo.width, height: photo.height });
          })
          .catch((e: unknown) => {
            if (stale) return;
            // No se vuelve a intentar con lo mismo; la imagen queda tal cual.
            changed.current = false;
            setBusy(false);
            setProblem(errorText(e, "No se pudo limpiar el fondo de la foto."));
          });
      },
      first ? 0 : SETTLE_MS,
    );
    return () => {
      stale = true;
      window.clearTimeout(timer);
      // La respuesta que llegue ya no cuenta: tampoco se sigue «limpiando».
      setBusy(false);
    };
  }, [clean, raw, path, sensitivity, ink]);

  /** Un ajuste cambiado a mano: hay que volver a limpiar (o a dejar la imagen tal cual). */
  const touch = <T,>(set: (value: T) => void) => (value: T) => {
    changed.current = true;
    set(value);
  };

  return (
    <div className="flex flex-col gap-3 rounded-md border border-app-line p-3">
      <Check label="Limpiar el fondo" checked={clean} onChange={touch(setClean)} />
      {clean && (
        <>
          <div className="flex items-center gap-3">
            <label htmlFor={sensitivityId} className="text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">
              Sensibilidad
            </label>
            <input
              id={sensitivityId}
              type="range"
              min={0}
              max={100}
              step={5}
              value={sensitivity}
              onChange={(e) => touch(setSensitivity)(Number(e.target.value))}
              className="h-1.5 flex-1 accent-brand-wine-hi"
            />
            <span className="w-8 text-right text-xs tabular-nums text-app-muted">{sensitivity}</span>
          </div>
          <Labelled label="Tinta de la foto">
            <Segmented
              label="Tinta de la foto"
              value={ink}
              onChange={touch(setInk)}
              options={[
                { value: "original", label: "Original" },
                { value: "black", label: "Negra" },
                { value: "blue", label: "Azul" },
              ]}
            />
          </Labelled>
          {/* Sobre papel y con su línea: se ve si el fondo ha quedado limpio y no la tapa. */}
          {stamp && !raw && !problem && (
            <div aria-hidden="true" className="relative flex h-24 items-end justify-center rounded-md px-6 pb-5" style={{ background: PAPER }}>
              <span className="absolute inset-x-6 bottom-5 border-b border-app-line" />
              <img src={stamp.previewUrl} alt="" className="relative max-h-16 max-w-full object-contain" />
            </div>
          )}
          <p role="status" className="text-xs text-app-muted">
            {busy ? "Limpiando el fondo…" : "Más sensibilidad conserva trazos tenues; menos, quita renglones y sombras."}
          </p>
          {problem && (
            <p role="alert" className="text-xs text-app-danger">
              {problem}
            </p>
          )}
        </>
      )}
    </div>
  );
}
