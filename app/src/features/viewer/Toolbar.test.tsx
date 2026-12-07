import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { Toolbar } from "./Toolbar";

afterEach(cleanup);

describe("Toolbar", () => {
  it("«de N» no se parte y el campo de página es estrecho", () => {
    render(<Toolbar zoom="fit" page={0} pageCount={1200} onZoom={() => {}} onGoto={() => {}} />);
    expect(screen.getByText("de 1200").className).toContain("whitespace-nowrap");
    const input = screen.getByRole("textbox", { name: "Ir a página" });
    expect(input.className).toContain("w-14");
    expect(input.className).not.toContain("w-full");
  });

  it("enseña el aviso que le pasan como estado", () => {
    const { rerender } = render(<Toolbar zoom="fit" page={0} pageCount={3} onZoom={() => {}} onGoto={() => {}} />);
    expect(screen.queryByRole("status")).toBeNull();
    rerender(<Toolbar zoom="fit" page={0} pageCount={3} onZoom={() => {}} onGoto={() => {}} notice="Esta página es una imagen" />);
    expect(screen.getByRole("status").textContent).toBe("Esta página es una imagen");
  });
});
