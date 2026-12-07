import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { SelectableText } from "../../ipc/types";
import { TextLayer } from "./TextLayer";

afterEach(cleanup);

const TEXT: SelectableText = {
  lines: [
    [
      { text: "Hola", x: 10, y: 20, w: 30, h: 12 },
      { text: "mundo", x: 45, y: 20, w: 40, h: 12 },
    ],
    [{ text: "Adiós", x: 10, y: 40, w: 35, h: 12 }],
  ],
  truncated: false,
};

const layer = (container: HTMLElement) => container.querySelector<HTMLElement>("[data-text-layer]")!;

describe("TextLayer", () => {
  it("pinta cada palabra en su sitio, a escala", () => {
    const { container } = render(<TextLayer text={TEXT} scale={2} selectable />);
    const words = [...container.querySelectorAll<HTMLElement>("[data-word]")];
    expect(words.map((w) => w.textContent)).toEqual(["Hola", "mundo", "Adiós"]);
    expect(words[1].style.left).toBe("90px");
    expect(words[1].style.top).toBe("40px");
    expect(words[1].style.fontSize).toBe("24px");
    expect(words[2].style.top).toBe("80px");
  });

  it("lo copiado conserva espacios y renglones", () => {
    const { container } = render(<TextLayer text={TEXT} scale={1} selectable />);
    expect(layer(container).textContent).toBe("Hola mundo\nAdiós\n");
  });

  it("mientras se arrastra, los huecos no hacen saltar la selección", () => {
    const { container } = render(<TextLayer text={TEXT} scale={1} selectable />);
    const el = layer(container);
    // Un fondo, el último del contenido y sin texto, recoge el ratón en los huecos.
    const end = el.lastElementChild as HTMLElement;
    expect(end.hasAttribute("data-end-of-content")).toBe(true);
    expect(end.textContent).toBe("");
    expect(el.hasAttribute("data-selecting")).toBe(false);
    fireEvent.pointerDown(el.querySelector("[data-word]")!);
    expect(el.hasAttribute("data-selecting")).toBe(true);
    fireEvent.pointerUp(window);
    expect(el.hasAttribute("data-selecting")).toBe(false);
  });

  it("solo responde al ratón si es seleccionable", () => {
    const on = render(<TextLayer text={TEXT} scale={1} selectable />);
    expect(layer(on.container).className).toContain("select-text");
    expect(layer(on.container).className).not.toContain("pointer-events-none");
    const off = render(<TextLayer text={TEXT} scale={1} selectable={false} />);
    expect(layer(off.container).className).toContain("pointer-events-none");
    expect(layer(off.container).className).toContain("select-none");
  });

  it("es un duplicado visual: oculto a los lectores de pantalla y sin colores crudos", () => {
    const { container } = render(<TextLayer text={TEXT} scale={1} selectable />);
    expect(layer(container).getAttribute("aria-hidden")).toBe("true");
    expect(container.innerHTML).not.toMatch(/(text|bg)-(red|blue|black|white|gray|slate|zinc)-?\d*/);
    expect(layer(container).className).toContain("text-transparent");
  });

  it("sin palabras no pinta nada", () => {
    const { container } = render(<TextLayer text={{ lines: [], truncated: false }} scale={1} selectable />);
    expect(container.querySelectorAll("[data-word]")).toHaveLength(0);
  });
});
