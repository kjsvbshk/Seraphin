import { afterEach, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { handleDrop, resolveMixedDrop, useMixedDrop } from "./drop";
import { MixedDropDialog } from "./MixedDropDialog";

const prototype = HTMLDialogElement.prototype;
const original = Object.getOwnPropertyDescriptors(prototype);

afterEach(() => {
  cleanup();
  resolveMixedDrop(null);
  for (const key of ["showModal", "close"] as const) {
    if (original[key]) Object.defineProperty(prototype, key, original[key]);
    else Reflect.deleteProperty(prototype, key);
  }
});

it("permite revisar el lote sin exponer rutas y descarta con Escape", () => {
  // jsdom no implementa los métodos del diálogo nativo.
  prototype.showModal = function () { this.open = true; };
  prototype.close = function () { this.open = false; };
  handleDrop(["C:/privado/acta.pdf", "C:/privado/foto.png", "C:/privado/otro.xyz"]);
  render(<MixedDropDialog />);
  const dialog = screen.getByRole("dialog");
  expect(dialog).not.toHaveTextContent("privado");
  expect(dialog).toHaveTextContent("acta.pdf");
  expect(dialog).toHaveTextContent("formato incompatible");
  expect(screen.getByRole("button", { name: "Ver PDF (1)" })).toBeEnabled();
  fireEvent(dialog, new Event("cancel"));
  expect(useMixedDrop.getState().paths).toEqual([]);
  expect(screen.queryByRole("dialog")).toBeNull();
});
