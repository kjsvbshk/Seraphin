import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SelectableText } from "../../ipc/types";

const pageText = vi.hoisted(() => vi.fn<(docId: string, page: number) => Promise<SelectableText>>());
vi.mock("../../ipc/client", () => ({
  pageText,
  pageUrl: (docId: string, index: number, width: number) => `spdf://${docId}/${index}?w=${Math.round(width)}`,
}));

import { PageList, pageNotice, type PageListHandle } from "./PageList";
import type { Tab } from "./store";

const WORDS: SelectableText = { lines: [[{ text: "Hola", x: 72, y: 72, w: 30, h: 12 }]], truncated: false };

let doc = 0;
function tab(zoom: Tab["zoom"] = 1, pages = 10): Tab {
  const id = `doc-${++doc}`;
  return {
    id,
    path: `C:/${id}.pdf`,
    name: `${id}.pdf`,
    status: "ready",
    zoom,
    page: 0,
    doc: { doc_id: id, name: `${id}.pdf`, page_count: pages, pages: Array.from({ length: pages }, () => [600, 800] as [number, number]) },
  };
}

beforeEach(() => {
  pageText.mockReset();
  pageText.mockResolvedValue(WORDS);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("PageList", () => {
  it("las páginas montadas piden su texto y lo pintan; las demás no", async () => {
    const t = tab();
    const { container } = render(<PageList tab={t} onPageChange={() => {}} />);
    await waitFor(() => expect(container.querySelectorAll("[data-word]").length).toBeGreaterThan(0));
    const asked = pageText.mock.calls.map(([, page]) => page).sort();
    // Sin alto medido se montan la primera y las dos de margen.
    expect(asked).toEqual([0, 1, 2]);
    expect(pageText).toHaveBeenCalledWith(t.doc?.doc_id, 0);
    expect(container.querySelector('[data-page="9"]')).toBeNull();
    expect(container.querySelector('[data-page="0"] [data-word]')?.textContent).toBe("Hola");
  });

  it("las palabras siguen la escala del zoom", async () => {
    const first = render(<PageList tab={tab(1)} onPageChange={() => {}} />);
    await waitFor(() => expect(first.container.querySelector("[data-word]")).not.toBeNull());
    // Al 100 %, un punto son 96/72 píxeles.
    expect(first.container.querySelector<HTMLElement>("[data-word]")?.style.left).toBe("96px");
    const second = render(<PageList tab={tab(2)} onPageChange={() => {}} />);
    await waitFor(() => expect(second.container.querySelector("[data-word]")).not.toBeNull());
    expect(second.container.querySelector<HTMLElement>("[data-word]")?.style.left).toBe("192px");
  });

  it("la imagen no estorba a la selección y el texto se puede seleccionar", async () => {
    const { container } = render(<PageList tab={tab()} onPageChange={() => {}} />);
    await waitFor(() => expect(container.querySelector("[data-text-layer]")).not.toBeNull());
    expect(container.querySelector("img")?.className).toContain("pointer-events-none");
    expect(container.querySelector("[data-text-layer]")?.className).toContain("select-text");
  });

  it("si el texto no se puede leer, la página se ve sin capa", async () => {
    pageText.mockRejectedValue(new Error("roto"));
    const { container } = render(<PageList tab={tab()} onPageChange={() => {}} />);
    await waitFor(() => expect(pageText).toHaveBeenCalled());
    await Promise.resolve();
    expect(container.querySelectorAll("img").length).toBe(3);
    expect(container.querySelector("[data-text-layer]")).toBeNull();
  });

  it("selectPageText selecciona el texto de esa página", async () => {
    const handle: { current: PageListHandle | null } = { current: null };
    const { container } = render(<PageList tab={tab()} onPageChange={() => {}} ref={handle} />);
    await waitFor(() => expect(container.querySelector('[data-page="1"] [data-word]')).not.toBeNull());
    handle.current?.selectPageText(1);
    const selection = window.getSelection();
    expect(selection?.toString()).toContain("Hola");
    expect(container.querySelector('[data-page="1"]')?.contains(selection?.anchorNode ?? null)).toBe(true);
  });
});

describe("pageNotice", () => {
  it("avisa solo de una página leída y sin palabras, o recortada", () => {
    expect(pageNotice(undefined)).toBeUndefined();
    expect(pageNotice({ status: "loading" })).toBeUndefined();
    expect(pageNotice({ status: "error" })).toBeUndefined();
    expect(pageNotice({ status: "ready", text: WORDS })).toBeUndefined();
    expect(pageNotice({ status: "ready", text: { lines: [], truncated: false } })).toMatch(/es una imagen/);
    expect(pageNotice({ status: "ready", text: { ...WORDS, truncated: true } })).toMatch(/solo se puede seleccionar una parte/);
  });
});
