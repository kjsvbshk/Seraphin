import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { AppHeader } from "./AppHeader";

beforeEach(() => {
  localStorage.clear();
  delete document.documentElement.dataset.theme;
});
afterEach(cleanup);

describe("AppHeader", () => {
  it("muestra la marca, el subtítulo y el isotipo", () => {
    const { container } = render(<AppHeader />);
    expect(screen.getByText("Seraphin")).toBeInTheDocument();
    expect(screen.getByText("PDF")).toBeInTheDocument();
    const img = container.querySelector("img");
    expect(img).not.toBeNull();
    expect(img?.getAttribute("src")).toContain("favicon.svg");
  });

  it("alterna el tema y lo guarda en localStorage", () => {
    render(<AppHeader />);
    expect(document.documentElement.dataset.theme).toBeUndefined();
    const toggle = screen.getByRole("button", { name: /tema/i });
    fireEvent.click(toggle);
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(localStorage.getItem("sp-theme")).toBe("light");
    fireEvent.click(toggle);
    expect(document.documentElement.dataset.theme).toBeUndefined();
    expect(localStorage.getItem("sp-theme")).toBe("dark");
  });

  it("restaura el tema guardado al montar", () => {
    localStorage.setItem("sp-theme", "light");
    render(<AppHeader />);
    expect(document.documentElement.dataset.theme).toBe("light");
  });
});
