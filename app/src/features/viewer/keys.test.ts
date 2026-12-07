import { describe, expect, it } from "vitest";
import { gotoIndex, viewerKeyAction } from "./keys";

const k = (key: string, extra: object = {}) => ({ key, ctrlKey: false, shiftKey: false, ...extra });

describe("viewerKeyAction", () => {
  it("Home/End/PageUp/PageDown navegan por páginas", () => {
    expect(viewerKeyAction(k("Home"))).toEqual({ type: "goto", target: "first" });
    expect(viewerKeyAction(k("End"))).toEqual({ type: "goto", target: "last" });
    expect(viewerKeyAction(k("PageUp"))).toEqual({ type: "goto", target: "prev" });
    expect(viewerKeyAction(k("PageDown"))).toEqual({ type: "goto", target: "next" });
  });

  it("se ignoran dentro de campos editables", () => {
    expect(viewerKeyAction(k("Home", { targetTag: "INPUT" }))).toBeNull();
    expect(viewerKeyAction(k("End", { targetTag: "textarea" }))).toBeNull();
    expect(viewerKeyAction(k("PageDown", { editable: true }))).toBeNull();
  });

  it("atajos con Ctrl", () => {
    expect(viewerKeyAction(k("w", { ctrlKey: true }))).toEqual({ type: "closeTab" });
    expect(viewerKeyAction(k("Tab", { ctrlKey: true }))).toEqual({ type: "cycleTab", dir: 1 });
    expect(viewerKeyAction(k("Tab", { ctrlKey: true, shiftKey: true }))).toEqual({ type: "cycleTab", dir: -1 });
    expect(viewerKeyAction(k("=", { ctrlKey: true }))).toEqual({ type: "zoom", dir: 1 });
    expect(viewerKeyAction(k("-", { ctrlKey: true }))).toEqual({ type: "zoom", dir: -1 });
    expect(viewerKeyAction(k("a"))).toBeNull();
  });

  it("Ctrl+A selecciona el texto de la página, salvo dentro de un campo", () => {
    expect(viewerKeyAction(k("a", { ctrlKey: true }))).toEqual({ type: "selectPage" });
    expect(viewerKeyAction(k("A", { ctrlKey: true }))).toEqual({ type: "selectPage" });
    expect(viewerKeyAction(k("a", { ctrlKey: true, targetTag: "INPUT" }))).toBeNull();
    expect(viewerKeyAction(k("a", { ctrlKey: true, editable: true }))).toBeNull();
  });
});

describe("gotoIndex", () => {
  it("acota al documento", () => {
    expect(gotoIndex("first", 5, 10)).toBe(0);
    expect(gotoIndex("last", 5, 10)).toBe(9);
    expect(gotoIndex("prev", 0, 10)).toBe(0);
    expect(gotoIndex("next", 9, 10)).toBe(9);
    expect(gotoIndex("next", 3, 10)).toBe(4);
  });
});
