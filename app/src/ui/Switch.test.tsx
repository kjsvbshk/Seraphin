import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Switch } from "./Switch";

afterEach(cleanup);

describe("Switch", () => {
  it("alterna al pulsar", () => {
    const onChange = vi.fn();
    render(<Switch checked={false} onChange={onChange} label="Usar OCR" />);
    fireEvent.click(screen.getByRole("switch", { name: "Usar OCR" }));
    expect(onChange).toHaveBeenCalledWith(true);
  });

  it("deshabilitado: aria-disabled, no cambia y sigue enfocable", () => {
    const onChange = vi.fn();
    render(<Switch checked={false} onChange={onChange} label="Usar OCR" disabled hint="Disponible pronto" />);
    const sw = screen.getByRole("switch", { name: "Usar OCR" });
    expect(sw).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(sw);
    expect(onChange).not.toHaveBeenCalled();
    sw.focus();
    expect(sw).toHaveFocus();
  });

  it("la pista se muestra y describe el interruptor", () => {
    render(<Switch checked={false} onChange={() => {}} label="Usar OCR" disabled hint="Disponible pronto" />);
    expect(screen.getByText("Disponible pronto")).toBeInTheDocument();
    expect(screen.getByRole("switch", { name: "Usar OCR" })).toHaveAccessibleDescription("Disponible pronto");
  });
});
