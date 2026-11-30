import { useEffect, useState } from "react";
import { textStatus } from "../../ipc/client";

export type TextState =
  | { kind: "idle" }
  | { kind: "loading" }
  | { kind: "ready"; total: number; withoutText: number; protected: boolean }
  /** El PDF pide contraseña para abrirse: no se puede saber (y el OCR lo rechaza). */
  | { kind: "password" }
  /** No se pudo comprobar; no bloquea nada. */
  | { kind: "error" };

const IDLE: TextState = { kind: "idle" };

/** Lo mismo que dice Rust al rechazar un PDF protegido (`OCR_PROTECTED` en `sp-pdf`). */
export const OCR_PROTECTED = "El PDF está protegido con contraseña: quítasela primero con «Desbloquear».";

/** ¿El OCR rechazaría este PDF por estar protegido? */
export function isProtected(state: TextState): boolean {
  return state.kind === "password" || (state.kind === "ready" && state.protected);
}

function errorCode(e: unknown): unknown {
  return typeof e === "object" && e !== null ? (e as { code?: unknown }).code : undefined;
}

/**
 * Qué páginas del PDF no tienen texto. Se consulta al cambiar de PDF y se descarta la respuesta
 * si mientras tanto el PDF ya es otro.
 */
export function useTextStatus(pdf: string | null): TextState {
  // `pdf: null` al montar: hasta que haya respuesta, un PDF elegido está «cargando».
  const [state, setState] = useState<{ pdf: string | null; value: TextState }>({ pdf: null, value: IDLE });

  useEffect(() => {
    if (!pdf) return;
    let current = true;
    const ask = (mayRetry: boolean) => {
      textStatus(pdf, null).then(
        (s) => {
          if (!current) return;
          const value: TextState = { kind: "ready", total: s.page_count, withoutText: s.pages_without_text.length, protected: s.protected };
          setState({ pdf, value });
        },
        (e: unknown) => {
          if (!current) return;
          const code = errorCode(e);
          // Rust corta un análisis cuando llega otro; si este sigue haciendo falta, se repite una vez.
          if (code === "cancelled" && mayRetry) ask(false);
          else setState({ pdf, value: { kind: code === "password" ? "password" : "error" } });
        },
      );
    };
    ask(true);
    return () => {
      current = false;
    };
  }, [pdf]);

  if (!pdf) return IDLE;
  return state.pdf === pdf ? state.value : { kind: "loading" };
}

/** «3 de 5 páginas no tienen texto.»; `null` si todas lo tienen o no se sabe. */
export function withoutTextMessage(state: TextState): string | null {
  if (state.kind !== "ready" || state.withoutText === 0) return null;
  const { withoutText: n, total } = state;
  if (total === 1) return "La página no tiene texto.";
  return n === 1 ? `1 de ${total} páginas no tiene texto.` : `${n} de ${total} páginas no tienen texto.`;
}
