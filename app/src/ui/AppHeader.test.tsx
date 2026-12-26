import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { AppHeader } from "./AppHeader";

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
});
