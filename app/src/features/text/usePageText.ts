/**
 * El texto seleccionable de cada página, pedido a Rust una vez y guardado en memoria mientras el
 * documento siga abierto. Es contenido del documento: no se registra ni se guarda en disco.
 */

import { useEffect, useState } from "react";
import { pageText } from "../../ipc/client";
import type { SelectableText } from "../../ipc/types";

export type PageTextState = { status: "loading" } | { status: "ready"; text: SelectableText } | { status: "error" };

/** Páginas que se guardan a la vez; al pasar, se olvida la usada hace más tiempo. */
export const MAX_PAGES = 40;

/** Por `docId:página`, en orden de uso: lo ya leído o la lectura en curso. */
const cache = new Map<string, SelectableText | Promise<SelectableText>>();

const keyOf = (docId: string, page: number) => `${docId}:${page}`;

function read(docId: string, page: number): SelectableText | Promise<SelectableText> {
  const key = keyOf(docId, page);
  const known = cache.get(key);
  if (known) {
    // Pasa a ser la más reciente.
    cache.delete(key);
    cache.set(key, known);
    return known;
  }
  let request: Promise<SelectableText>;
  try {
    request = Promise.resolve(pageText(docId, page));
  } catch (e) {
    request = Promise.reject(e instanceof Error ? e : new Error(String(e)));
  }
  const pending: Promise<SelectableText> = request.then(
    (text) => {
      // Lo que llega por IPC se comprueba antes de pintarlo.
      if (!text || !Array.isArray(text.lines)) throw new Error("Respuesta inesperada de page_text.");
      if (cache.get(key) === pending) cache.set(key, text);
      return text;
    },
    (e: unknown) => {
      if (cache.get(key) === pending) cache.delete(key);
      throw e;
    },
  );
  cache.set(key, pending);
  while (cache.size > MAX_PAGES) {
    const oldest = cache.keys().next().value;
    if (oldest === undefined) break;
    cache.delete(oldest);
  }
  return pending;
}

/** Olvida lo guardado de un documento (al cerrarlo). */
export function forgetPageText(docId: string): void {
  const prefix = `${docId}:`;
  for (const key of [...cache.keys()]) if (key.startsWith(prefix)) cache.delete(key);
}

/** El texto de una página (desde 0); `undefined` mientras falte `docId` o `enabled` sea falso. */
export function usePageText(docId: string | undefined, page: number, enabled = true): PageTextState | undefined {
  const key = docId && enabled ? keyOf(docId, page) : null;
  const [state, setState] = useState<{ key: string; value: PageTextState } | null>(null);

  useEffect(() => {
    if (!key || !docId) return;
    const found = read(docId, page);
    if (!(found instanceof Promise)) {
      setState({ key, value: { status: "ready", text: found } });
      return;
    }
    let current = true;
    setState({ key, value: { status: "loading" } });
    found.then(
      (text) => {
        if (current) setState({ key, value: { status: "ready", text } });
      },
      () => {
        if (current) setState({ key, value: { status: "error" } });
      },
    );
    return () => {
      current = false;
    };
  }, [key, docId, page]);

  if (!key || !docId) return undefined;
  if (state?.key === key) return state.value;
  // Antes del efecto: lo ya guardado se entrega al momento, sin parpadeo.
  const known = cache.get(key);
  return known && !(known instanceof Promise) ? { status: "ready", text: known } : { status: "loading" };
}
