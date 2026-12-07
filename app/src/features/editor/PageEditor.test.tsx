import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SelectableText } from "../../ipc/types";

const pageText = vi.hoisted(() => vi.fn<(docId: string, page: number) => Promise<SelectableText>>());
vi.mock("../../ipc/client", () => ({
  pageText,
  pageUrl: (docId: string, index: number) => `spdf://${docId}/${index}`,
}));

import { PageEditor, type DrawTool, type EditorItem, type PageEditorProps } from "./PageEditor";

const WORDS: SelectableText = { lines: [[{ text: "Hola", x: 50, y: 50, w: 30, h: 12 }]], truncated: false };
const ITEM: EditorItem = {
  id: "el-1",
  page: 1,
  geometry: { at: { x: 100, y: 100, w: 40, h: 20 } },
  label: "Rectángulo",
  render: () => <span />,
};

let doc = 0;

function mount(tool: DrawTool, extra: Partial<PageEditorProps> = {}) {
  const props = {
    onPage: vi.fn(),
    onSelect: vi.fn(),
    onCreate: vi.fn(),
    onChange: vi.fn(),
    onDelete: vi.fn(),
  };
  const view = render(
    <PageEditor docId={`doc-${++doc}`} pages={[[300, 400]]} page={1} items={[ITEM]} selectedId="el-1" tool={tool} {...props} {...extra} />,
  );
  const surface = screen.getByRole("group", { name: "Página 1 de 1" });
  surface.getBoundingClientRect = () => ({ left: 0, top: 0, width: 300, height: 400 }) as DOMRect;
  return { ...view, ...props, surface };
}

const at = (clientX: number, clientY: number) => ({ clientX, clientY, button: 0, pointerId: 1 });
const word = async (container: HTMLElement) => {
  await waitFor(() => expect(container.querySelector("[data-word]")).not.toBeNull());
  return container.querySelector<HTMLElement>("[data-word]")!;
};

beforeEach(() => {
  pageText.mockReset();
  pageText.mockResolvedValue(WORDS);
});
afterEach(cleanup);

describe("PageEditor: texto seleccionable", () => {
  it("pide el texto de la página a la vista (base 0) y lo pinta bajo los elementos", async () => {
    const { container } = mount("select");
    const found = await word(container);
    expect(pageText).toHaveBeenCalledWith(`doc-${doc}`, 0);
    const item = container.querySelector('[data-item="el-1"]')!;
    // Antes en el documento = por debajo: los elementos colocados siguen recibiendo el ratón.
    expect(found.compareDocumentPosition(item) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("solo se puede seleccionar con la herramienta de elegir", async () => {
    const select = mount("select");
    await word(select.container);
    expect(select.container.querySelector("[data-text-layer]")?.className).toContain("select-text");
    cleanup();
    const draw = mount("box");
    await word(draw.container);
    expect(draw.container.querySelector("[data-text-layer]")?.className).toContain("pointer-events-none");
  });

  it("empezar a seleccionar texto no deselecciona el elemento elegido", async () => {
    const { container, surface, onSelect } = mount("select");
    const found = await word(container);
    fireEvent.pointerDown(found, at(60, 55));
    fireEvent.pointerMove(surface, at(90, 58));
    fireEvent.pointerUp(surface, at(90, 58));
    expect(onSelect).not.toHaveBeenCalled();
  });

  it("un clic sin arrastrar sobre una palabra sí deselecciona", async () => {
    const { container, surface, onSelect } = mount("select");
    const found = await word(container);
    fireEvent.pointerDown(found, at(60, 55));
    expect(onSelect).not.toHaveBeenCalled();
    fireEvent.pointerUp(surface, at(61, 55));
    expect(onSelect).toHaveBeenCalledTimes(1);
    expect(onSelect).toHaveBeenCalledWith(null);
  });

  it("un clic sobre la página, fuera del texto, deselecciona al momento", async () => {
    const { container, surface, onSelect } = mount("select");
    await word(container);
    fireEvent.pointerDown(surface, at(200, 300));
    expect(onSelect).toHaveBeenCalledWith(null);
  });

  it("con una herramienta de dibujo, arrastrar sobre el texto dibuja", async () => {
    const { container, surface, onCreate, onSelect } = mount("box");
    await word(container);
    fireEvent.pointerDown(surface, at(50, 50));
    fireEvent.pointerMove(surface, at(120, 90));
    fireEvent.pointerUp(surface, at(120, 90));
    expect(onCreate).toHaveBeenCalledTimes(1);
    expect(onCreate.mock.calls[0][0]).toEqual({ at: { x: 50, y: 50, w: 70, h: 40 } });
    expect(onSelect).not.toHaveBeenCalled();
  });

  it("si el texto no se puede leer, el editor funciona igual, sin capa", async () => {
    pageText.mockRejectedValue(new Error("roto"));
    const { container, surface, onSelect } = mount("select");
    await waitFor(() => expect(pageText).toHaveBeenCalled());
    expect(container.querySelector("[data-text-layer]")).toBeNull();
    fireEvent.pointerDown(surface, at(200, 300));
    expect(onSelect).toHaveBeenCalledWith(null);
  });
});

describe("PageEditor: a todo el hueco y elementos bloqueados", () => {
  it("con `fill` no trae barra propia y el zoom lo manda quien lo usa", async () => {
    const { surface, container } = mount("select", { fill: true, zoom: 2, onZoom: vi.fn() });
    await word(container);
    expect(screen.queryByRole("toolbar", { name: "Página y zoom" })).toBeNull();
    // 300 pt al 200 %: 300 × 96/72 × 2.
    expect(surface.style.width).toBe("800px");
  });

  it("sin `fill` sigue con su barra", () => {
    mount("select");
    expect(screen.getByRole("toolbar", { name: "Página y zoom" })).toBeInTheDocument();
  });

  it("un elemento bloqueado se elige, pero ni el ratón ni el teclado lo mueven o borran", async () => {
    const { container, surface, onChange, onDelete, onSelect } = mount("select", { items: [{ ...ITEM, locked: true }], selectedId: null });
    const item = container.querySelector<HTMLElement>('[data-item="el-1"]')!;
    expect(item).toHaveAccessibleName(/^Rectángulo \(bloqueado\)/);
    fireEvent.pointerDown(item, at(110, 110));
    fireEvent.pointerMove(surface, at(150, 150));
    fireEvent.pointerUp(surface, at(150, 150));
    expect(onSelect).toHaveBeenCalledWith("el-1");
    fireEvent.keyDown(item, { key: "ArrowRight" });
    fireEvent.keyDown(item, { key: "Delete" });
    expect(onChange).not.toHaveBeenCalled();
    expect(onDelete).not.toHaveBeenCalled();
    expect(item.querySelector("[data-handle]")).toBeNull();
  });
});
