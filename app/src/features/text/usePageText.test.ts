import { renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SelectableText } from "../../ipc/types";

const pageText = vi.hoisted(() => vi.fn<(docId: string, page: number) => Promise<SelectableText>>());
vi.mock("../../ipc/client", () => ({ pageText }));

import { forgetPageText, MAX_PAGES, usePageText } from "./usePageText";

const text = (word: string): SelectableText => ({ lines: [[{ text: word, x: 1, y: 2, w: 3, h: 4 }]], truncated: false });

/** Una promesa que se resuelve cuando se le dice. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

let doc = 0;
/** Un documento distinto en cada prueba: la caché es del módulo. */
const freshDoc = () => `doc-${++doc}`;

beforeEach(() => {
  pageText.mockReset();
});

describe("usePageText", () => {
  it("pasa de leyendo a listo", async () => {
    const id = freshDoc();
    pageText.mockResolvedValue(text("Hola"));
    const { result } = renderHook(() => usePageText(id, 0));
    expect(result.current).toEqual({ status: "loading" });
    await waitFor(() => expect(result.current).toEqual({ status: "ready", text: text("Hola") }));
    expect(pageText).toHaveBeenCalledWith(id, 0);
  });

  it("sin documento o desactivado no pide nada", () => {
    const { result } = renderHook(() => usePageText(undefined, 0));
    expect(result.current).toBeUndefined();
    const id = freshDoc();
    const off = renderHook(() => usePageText(id, 0, false));
    expect(off.result.current).toBeUndefined();
    expect(pageText).not.toHaveBeenCalled();
  });

  it("dos usos de la misma página hacen una sola llamada", async () => {
    const id = freshDoc();
    pageText.mockResolvedValue(text("Hola"));
    const a = renderHook(() => usePageText(id, 2));
    const b = renderHook(() => usePageText(id, 2));
    await waitFor(() => expect(a.result.current?.status).toBe("ready"));
    await waitFor(() => expect(b.result.current?.status).toBe("ready"));
    expect(pageText).toHaveBeenCalledTimes(1);
    // Y una tercera, ya con la respuesta guardada, tampoco.
    const c = renderHook(() => usePageText(id, 2));
    expect(c.result.current).toEqual({ status: "ready", text: text("Hola") });
    expect(pageText).toHaveBeenCalledTimes(1);
  });

  it("la respuesta de una página que ya no se mira no se entrega", async () => {
    const id = freshDoc();
    const first = deferred<SelectableText>();
    pageText.mockImplementation((_doc, page) => (page === 0 ? first.promise : Promise.resolve(text("Dos"))));
    const { result, rerender } = renderHook(({ page }) => usePageText(id, page), { initialProps: { page: 0 } });
    rerender({ page: 1 });
    await waitFor(() => expect(result.current).toEqual({ status: "ready", text: text("Dos") }));
    first.resolve(text("Uno"));
    await Promise.resolve();
    expect(result.current).toEqual({ status: "ready", text: text("Dos") });
  });

  it("un error se dice y no se guarda", async () => {
    const id = freshDoc();
    pageText.mockRejectedValueOnce(new Error("roto"));
    const failed = renderHook(() => usePageText(id, 0));
    await waitFor(() => expect(failed.result.current).toEqual({ status: "error" }));
    pageText.mockResolvedValue(text("Ahora"));
    const again = renderHook(() => usePageText(id, 0));
    await waitFor(() => expect(again.result.current?.status).toBe("ready"));
    expect(pageText).toHaveBeenCalledTimes(2);
  });

  it("una respuesta que no es texto de página es un error", async () => {
    pageText.mockResolvedValue(undefined as unknown as SelectableText);
    const id = freshDoc();
    const { result } = renderHook(() => usePageText(id, 0));
    await waitFor(() => expect(result.current).toEqual({ status: "error" }));
  });

  it("si la llamada falla al hacerse, también es un error", async () => {
    pageText.mockImplementation(() => {
      throw new Error("sin puente");
    });
    const id = freshDoc();
    const { result } = renderHook(() => usePageText(id, 0));
    await waitFor(() => expect(result.current).toEqual({ status: "error" }));
  });

  it("olvidar un documento obliga a pedirlo otra vez", async () => {
    const id = freshDoc();
    pageText.mockResolvedValue(text("Hola"));
    const first = renderHook(() => usePageText(id, 0));
    await waitFor(() => expect(first.result.current?.status).toBe("ready"));
    forgetPageText(id);
    const second = renderHook(() => usePageText(id, 0));
    expect(second.result.current).toEqual({ status: "loading" });
    await waitFor(() => expect(second.result.current?.status).toBe("ready"));
    expect(pageText).toHaveBeenCalledTimes(2);
  });

  it("guarda como mucho MAX_PAGES páginas", async () => {
    const id = freshDoc();
    pageText.mockResolvedValue(text("x"));
    for (let page = 0; page <= MAX_PAGES; page++) {
      const { result, unmount } = renderHook(() => usePageText(id, page));
      await waitFor(() => expect(result.current?.status).toBe("ready"));
      unmount();
    }
    expect(pageText).toHaveBeenCalledTimes(MAX_PAGES + 1);
    // La primera ya se olvidó; la última sigue guardada.
    renderHook(() => usePageText(id, MAX_PAGES));
    expect(pageText).toHaveBeenCalledTimes(MAX_PAGES + 1);
    renderHook(() => usePageText(id, 0));
    expect(pageText).toHaveBeenCalledTimes(MAX_PAGES + 2);
  });
});
