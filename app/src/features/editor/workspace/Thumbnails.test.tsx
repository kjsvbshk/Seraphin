import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("../../../ipc/client", () => ({
  pageUrl: (docId: string, index: number, width: number) => `spdf://${docId}/${index}?w=${Math.round(width)}`,
}));

import { Thumbnails } from "./Thumbnails";

afterEach(cleanup);

const pages: [number, number][] = [
  [600, 800],
  [800, 600],
  [600, 800],
];

describe("Thumbnails", () => {
  it("una miniatura por página, con su número; la actual está marcada", () => {
    render(<Thumbnails docId="d" pages={pages} page={2} onPage={() => {}} />);
    const nav = screen.getByRole("navigation", { name: "Páginas" });
    const buttons = [...nav.querySelectorAll("button")];
    expect(buttons.map((b) => b.getAttribute("aria-label"))).toEqual(["Página 1", "Página 2", "Página 3"]);
    expect(buttons.map((b) => b.getAttribute("aria-current"))).toEqual([null, "page", null]);
    expect(buttons[0]).toHaveTextContent("1");
  });

  it("las imágenes se piden pequeñas y solo al acercarse", () => {
    const { container } = render(<Thumbnails docId="d" pages={pages} page={1} onPage={() => {}} />);
    const images = [...container.querySelectorAll("img")];
    expect(images).toHaveLength(3);
    for (const img of images) expect(img.getAttribute("loading")).toBe("lazy");
    expect(images[1].getAttribute("src")).toMatch(/^spdf:\/\/d\/1\?w=\d+$/);
    expect(Number(images[1].getAttribute("src")!.split("w=")[1])).toBeLessThanOrEqual(400);
  });

  it("elegir una miniatura cambia de página; las flechas también", () => {
    const onPage = vi.fn();
    render(<Thumbnails docId="d" pages={pages} page={2} onPage={onPage} />);
    fireEvent.click(screen.getByRole("button", { name: "Página 3" }));
    expect(onPage).toHaveBeenLastCalledWith(3);
    fireEvent.keyDown(screen.getByRole("button", { name: "Página 2" }), { key: "ArrowUp" });
    expect(onPage).toHaveBeenLastCalledWith(1);
    fireEvent.keyDown(screen.getByRole("button", { name: "Página 2" }), { key: "ArrowDown" });
    expect(onPage).toHaveBeenLastCalledWith(3);
  });

  it("solo la actual es parada de tabulador", () => {
    render(<Thumbnails docId="d" pages={pages} page={2} onPage={() => {}} />);
    expect([1, 2, 3].map((n) => screen.getByRole("button", { name: `Página ${n}` }).getAttribute("tabindex"))).toEqual(["-1", "0", "-1"]);
  });

  it("sin documento no pide imágenes", () => {
    const { container } = render(<Thumbnails docId={undefined} pages={pages} page={1} onPage={() => {}} />);
    expect(container.querySelectorAll("img")).toHaveLength(0);
  });
});
