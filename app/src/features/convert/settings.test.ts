import { beforeEach, describe, expect, it, vi } from "vitest";

beforeEach(() => {
  localStorage.clear();
  vi.resetModules();
});

describe("useSettings", () => {
  it("una preferencia antigua de Office no implica consentimiento", async () => {
    localStorage.setItem("sp-settings", JSON.stringify({ engineMode: "ms_office", timeoutSec: 240 }));
    const { readSettings } = await import("./settings");
    expect(readSettings()).toMatchObject({ engineMode: "auto", timeoutSec: 240 });
  });
  it("por defecto: automático y 180 s", async () => {
    const { useSettings } = await import("./settings");
    expect(useSettings.getState().engineMode).toBe("auto");
    expect(useSettings.getState().timeoutSec).toBe(180);
  });

  it("cambiar y recargar conserva el valor", async () => {
    const first = await import("./settings");
    first.useSettings.getState().setEngineMode("libre_office");
    first.useSettings.getState().setTimeoutSec(240);
    vi.resetModules();
    const again = await import("./settings");
    expect(again.useSettings.getState().engineMode).toBe("libre_office");
    expect(again.useSettings.getState().timeoutSec).toBe(240);
  });

  it("el tiempo límite se acota a 30–1800 s", async () => {
    const { useSettings, clampTimeout } = await import("./settings");
    expect(clampTimeout(5)).toBe(30);
    expect(clampTimeout(99999)).toBe(1800);
    expect(clampTimeout(Number.NaN)).toBe(180);
    useSettings.getState().setTimeoutSec(10);
    expect(useSettings.getState().timeoutSec).toBe(30);
  });

  it("datos guardados inválidos vuelven a los valores por defecto", async () => {
    localStorage.setItem("sp-settings", JSON.stringify({ engineMode: "msoffice", timeoutSec: "x" }));
    const { readSettings } = await import("./settings");
    expect(readSettings()).toEqual({ engineMode: "auto", timeoutSec: 180, ocrLangs: ["spa", "eng"] });
    localStorage.setItem("sp-settings", "{no json");
    expect(readSettings()).toEqual({ engineMode: "auto", timeoutSec: 180, ocrLangs: ["spa", "eng"] });
  });

  it("las opciones de un trabajo llevan el motor y el tiempo límite", async () => {
    const { useSettings, convertOptions } = await import("./settings");
    useSettings.getState().setEngineMode("ms_office");
    expect(convertOptions()).toEqual({ to: "pdf", engine_mode: "ms_office", timeout_sec: 180 });
  });

  it("idiomas de OCR: por defecto español e inglés, y se conservan al recargar", async () => {
    const first = await import("./settings");
    expect(first.useSettings.getState().ocrLangs).toEqual(["spa", "eng"]);
    first.useSettings.getState().setOcrLangs(["fra"]);
    vi.resetModules();
    const again = await import("./settings");
    expect(again.useSettings.getState().ocrLangs).toEqual(["fra"]);
  });

  it("idiomas de OCR: solo se aceptan de 1 a 3 códigos distintos; si no, los de por defecto", async () => {
    const { readSettings, useSettings } = await import("./settings");
    for (const bad of [[], ["a", "b", "c", "d"], "spa", [1], ["spa", ""]]) {
      localStorage.setItem("sp-settings", JSON.stringify({ ocrLangs: bad }));
      expect(readSettings().ocrLangs, JSON.stringify(bad)).toEqual(["spa", "eng"]);
    }
    localStorage.setItem("sp-settings", JSON.stringify({ ocrLangs: ["deu", "deu", "eng"] }));
    expect(readSettings().ocrLangs).toEqual(["deu", "eng"]);
    useSettings.getState().setOcrLangs([]);
    expect(useSettings.getState().ocrLangs).toEqual(["spa", "eng"]);
    useSettings.getState().setOcrLangs(["a", "b", "c", "d"]);
    expect(useSettings.getState().ocrLangs).toEqual(["a", "b", "c"]);
  });

  it("quien usaba Office recibe un único aviso del cambio", async () => {
    localStorage.setItem("sp-settings", JSON.stringify({ engineMode: "ms_office", timeoutSec: 240 }));
    vi.resetModules();
    const { officeModeNotice } = await import("./settings");
    expect(officeModeNotice()).toMatch(/Microsoft Office/);
    expect(officeModeNotice()).toBeNull();
    expect(JSON.parse(localStorage.getItem("sp-settings") ?? "{}")).toMatchObject({ engineMode: "auto", timeoutSec: 240 });
  });
});
