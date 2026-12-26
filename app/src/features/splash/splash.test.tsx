import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { SplashGate } from "./SplashGate";
import { SplashScreen } from "./SplashScreen";
import { settleStartup, useStartup } from "./startup";
import faviconSvg from "../../../public/favicon.svg?raw";

beforeEach(() => useStartup.setState({ ready: false }));
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const splash = () => screen.getByRole("status", { name: "Iniciando Seraphin PDF" });

/**
 * Final de una animación de la raíz. jsdom no tiene `AnimationEvent`, y React escucha entonces el
 * nombre con prefijo: se emiten los dos (React solo atiende uno).
 */
function endAnimation(el: Element) {
  fireEvent.animationEnd(el);
  fireEvent(el, new Event("webkitAnimationEnd", { bubbles: true }));
}

/** Formas del SVG (sin grupos) con todos sus atributos, en orden de documento. */
function shapes(root: ParentNode): string[] {
  return [...root.querySelectorAll("rect, path, circle")].map(
    (el) =>
      el.tagName.toLowerCase() +
      " " +
      [...el.attributes]
        .map((a) => `${a.name}=${a.value}`)
        .sort()
        .join(" "),
  );
}

describe("SplashScreen", () => {
  it("usa el isotipo original sin tocar sus formas", () => {
    const original = new DOMParser().parseFromString(faviconSvg, "image/svg+xml");
    const { container } = render(<SplashScreen ready={false} onDone={() => {}} />);
    const inline = container.querySelector("svg");
    expect(inline?.getAttribute("viewBox")).toBe(original.documentElement.getAttribute("viewBox"));
    expect(shapes(inline as SVGElement)).toEqual(shapes(original));
    expect(shapes(original)).toHaveLength(9);
  });

  it("si la app está lista antes, la secuencia se completa y luego sale", () => {
    const onDone = vi.fn();
    render(<SplashScreen ready onDone={onDone} />);
    expect(splash().className).not.toContain("splash--exit");
    endAnimation(splash());
    expect(splash().className).toContain("splash--exit");
    expect(onDone).not.toHaveBeenCalled();
    endAnimation(splash());
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it("si la app tarda más, espera con un aviso y no sale hasta que esté lista", () => {
    const onDone = vi.fn();
    const { rerender } = render(<SplashScreen ready={false} onDone={onDone} />);
    expect(screen.queryByText("Preparando…")).toBeNull();
    endAnimation(splash());
    expect(screen.getByText("Preparando…")).toBeInTheDocument();
    expect(splash().className).not.toContain("splash--exit");
    rerender(<SplashScreen ready onDone={onDone} />);
    expect(splash().className).toContain("splash--exit");
    expect(screen.queryByText("Preparando…")).toBeNull();
    endAnimation(splash());
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it("mide el destino al terminar la entrada y corrige el recorrido al redimensionar", () => {
    let resize = () => {};
    const disconnect = vi.fn();
    vi.stubGlobal("ResizeObserver", class {
      constructor(measure: () => void) { resize = measure; }
      observe() {}
      disconnect = disconnect;
    });
    vi.stubGlobal("matchMedia", () => ({ matches: false }));
    const { container, unmount } = render(
      <>
        <img data-splash-target="" alt="" />
        <SplashScreen ready onDone={() => {}} />
      </>,
    );
    const source = container.querySelector(".splash__emblem")!;
    const target = container.querySelector("img")!;
    vi.spyOn(source, "getBoundingClientRect").mockReturnValue(new DOMRect(400, 200, 200, 200));
    vi.spyOn(target, "getBoundingClientRect").mockReturnValue(new DOMRect(16, 8, 24, 24));
    expect(splash()).not.toHaveAttribute("data-dock");
    endAnimation(splash());
    expect(splash()).toHaveAttribute("data-dock");
    expect(splash().style.getPropertyValue("--dock-x")).toBe("-472px");
    expect(splash().style.getPropertyValue("--dock-y")).toBe("-280px");
    expect(splash().style.getPropertyValue("--dock-scale")).toBe("0.12");
    vi.mocked(source.getBoundingClientRect).mockReturnValue(new DOMRect(600, 200, 200, 200));
    resize();
    expect(splash().style.getPropertyValue("--dock-x")).toBe("-672px");
    unmount();
    expect(disconnect).toHaveBeenCalled();
  });

  it("con movimiento reducido conserva la entrada y el fundido sin desplazar el logo", () => {
    vi.stubGlobal("matchMedia", () => ({ matches: true }));
    const onDone = vi.fn();
    const { container } = render(<><img data-splash-target="" alt="" /><SplashScreen ready onDone={onDone} /></>);
    vi.spyOn(container.querySelector("img")!, "getBoundingClientRect").mockReturnValue(new DOMRect(16, 8, 24, 24));
    vi.spyOn(container.querySelector(".splash__emblem")!, "getBoundingClientRect").mockReturnValue(new DOMRect(200, 300, 200, 200));
    endAnimation(splash());
    expect(splash()).not.toHaveAttribute("data-dock");
    expect(splash().className).toContain("splash--exit");
    endAnimation(splash());
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it("las animaciones de los hijos no cuentan como final de la secuencia", () => {
    const onDone = vi.fn();
    render(<SplashScreen ready onDone={onDone} />);
    endAnimation(screen.getByText("SERAPHIN"));
    expect(splash().className).not.toContain("splash--exit");
  });

  it("sin eventos de animación, los temporizadores de respaldo levantan el telón", () => {
    vi.useFakeTimers();
    const onDone = vi.fn();
    render(<SplashScreen ready onDone={onDone} />);
    act(() => void vi.advanceTimersByTime(5_000));
    expect(splash().className).toContain("splash--exit");
    act(() => void vi.advanceTimersByTime(1_200));
    expect(onDone).toHaveBeenCalledTimes(1);
  });
});

describe("SplashGate", () => {
  it("la interfaz queda inerte hasta que termina la salida; después el telón desaparece", () => {
    render(
      <SplashGate>
        <button type="button">Dentro</button>
      </SplashGate>,
    );
    const app = screen.getByText("Dentro").parentElement as HTMLElement;
    expect(app).toHaveAttribute("inert");
    endAnimation(splash());
    act(() => useStartup.setState({ ready: true }));
    expect(app).toHaveAttribute("inert");
    endAnimation(splash());
    expect(app).not.toHaveAttribute("inert");
    expect(screen.queryByRole("status", { name: "Iniciando Seraphin PDF" })).toBeNull();
    expect(screen.getByText("Dentro")).toBeInTheDocument();
  });
});

describe("settleStartup", () => {
  it("espera a todas las tareas, aunque alguna falle", async () => {
    let finish: () => void = () => {};
    const slow = new Promise<void>((r) => (finish = r));
    const done = settleStartup([slow, Promise.reject(new Error("x"))]);
    await Promise.resolve();
    expect(useStartup.getState().ready).toBe(false);
    finish();
    await done;
    expect(useStartup.getState().ready).toBe(true);
  });

  it("una tarea colgada no deja la app tras el telón: hay tope de espera", async () => {
    vi.useFakeTimers();
    const done = settleStartup([new Promise(() => {})], 50);
    await vi.advanceTimersByTimeAsync(49);
    expect(useStartup.getState().ready).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    await done;
    expect(useStartup.getState().ready).toBe(true);
  });
});
