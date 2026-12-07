import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Tour, TourOffer } from "./Tour";
import { SEEN_KEY, useTour } from "./store";
import type { TourDef } from "./tours";

const DEF: TourDef = {
  id: "prueba",
  name: "Prueba",
  steps: [
    { title: "Hola", text: "Esto es una prueba." },
    { target: "zona-a", title: "Zona A", text: "Aquí está A." },
    { target: "no-existe", title: "Fantasma", text: "No debería salir.", optional: true },
    { target: "zona-b", title: "Zona B", text: "Aquí está B." },
  ],
};

function Page() {
  return (
    <div>
      <button type="button">Fuera</button>
      <div data-tour="zona-a">A</div>
      <div data-tour="zona-b">B</div>
      <Tour />
    </div>
  );
}

beforeEach(() => {
  localStorage.clear();
  useTour.getState().reset();
});
afterEach(cleanup);

const start = () => act(() => useTour.getState().start(DEF));

describe("Tour", () => {
  it("sin guía en marcha no pinta nada", () => {
    render(<Page />);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("es un diálogo con título, texto y el paso en el que va; se salta las zonas que no están", () => {
    render(<Page />);
    start();
    const dialog = screen.getByRole("dialog", { name: "Hola" });
    expect(dialog).toHaveAttribute("aria-modal", "true");
    expect(dialog).toHaveAccessibleDescription("Esto es una prueba.");
    expect(dialog).toHaveTextContent("Paso 1 de 3");
    expect(dialog).toContainElement(document.activeElement as HTMLElement);
    expect(screen.getByRole("button", { name: "Anterior" })).toBeDisabled();
  });

  it("Siguiente y Anterior recorren los pasos; el último termina y la guía queda vista", () => {
    render(<Page />);
    start();
    fireEvent.click(screen.getByRole("button", { name: "Siguiente" }));
    expect(screen.getByRole("dialog", { name: "Zona A" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Siguiente" }));
    expect(screen.getByRole("dialog", { name: "Zona B" })).toHaveTextContent("Paso 3 de 3");
    fireEvent.click(screen.getByRole("button", { name: "Anterior" }));
    expect(screen.getByRole("dialog", { name: "Zona A" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Siguiente" }));
    fireEvent.click(screen.getByRole("button", { name: "Terminar" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(JSON.parse(localStorage.getItem(SEEN_KEY) ?? "[]")).toContain("prueba");
  });

  it("con el teclado: flechas para moverse y Esc para salir (también queda vista)", () => {
    render(<Page />);
    start();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "ArrowRight" });
    expect(screen.getByRole("dialog", { name: "Zona A" })).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "ArrowLeft" });
    expect(screen.getByRole("dialog", { name: "Hola" })).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(useTour.getState().seen).toContain("prueba");
  });

  it("«Saltar guía» la cierra y devuelve el foco a donde estaba", () => {
    render(<Page />);
    const outside = screen.getByRole("button", { name: "Fuera" });
    outside.focus();
    start();
    fireEvent.click(screen.getByRole("button", { name: "Saltar guía" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(outside).toHaveFocus();
  });

  it("el foco no sale del diálogo con Tab", () => {
    render(<Page />);
    start();
    const buttons = [...screen.getByRole("dialog").querySelectorAll("button:not([disabled])")] as HTMLElement[];
    buttons[buttons.length - 1].focus();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Tab" });
    expect(buttons[0]).toHaveFocus();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Tab", shiftKey: true });
    expect(buttons[buttons.length - 1]).toHaveFocus();
  });

  it("el foco se desliza hasta la zona del paso, y sin animación si el sistema pide menos movimiento", () => {
    render(<Page />);
    const zone = document.querySelector<HTMLElement>('[data-tour="zona-a"]');
    if (!zone) throw new Error("falta la zona");
    zone.getBoundingClientRect = () => ({ top: 100, left: 200, width: 300, height: 50, right: 500, bottom: 150, x: 200, y: 100, toJSON: () => ({}) });
    start();
    fireEvent.click(screen.getByRole("button", { name: "Siguiente" }));
    const spot = document.querySelector<HTMLElement>("[data-tour-spot]");
    expect(spot).not.toBeNull();
    expect(spot?.style.top).toBe("94px");
    expect(spot?.style.left).toBe("194px");
    expect(spot?.style.width).toBe("312px");
    expect(spot?.style.height).toBe("62px");
    expect(spot?.className).toMatch(/transition/);
    expect(spot?.className).toMatch(/motion-reduce:transition-none/);
  });
});

describe("TourOffer", () => {
  it("ofrece la guía de una herramienta la primera vez; «Ahora no» no vuelve a ofrecerla", () => {
    render(<TourOffer tour={DEF} />);
    expect(screen.getByText(/Prueba/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Ahora no" }));
    expect(screen.queryByRole("button", { name: "Ver la guía" })).not.toBeInTheDocument();
    cleanup();
    render(<TourOffer tour={DEF} />);
    expect(screen.queryByRole("button", { name: "Ver la guía" })).not.toBeInTheDocument();
  });

  it("«Ver la guía» la pone en marcha", () => {
    render(
      <>
        <TourOffer tour={DEF} />
        <Tour />
      </>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Ver la guía" }));
    expect(screen.getByRole("dialog", { name: "Hola" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Ver la guía" })).not.toBeInTheDocument();
  });
});
