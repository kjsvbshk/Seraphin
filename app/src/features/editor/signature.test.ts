import { describe, expect, it } from "vitest";
import { pngBase64, renderStrokes, renderTyped } from "./signature";

describe("firma", () => {
  it("solo da el base64 de un PNG dentro del tope", () => {
    expect(pngBase64("data:image/png;base64,AAAA")).toBe("AAAA");
    expect(() => pngBase64("data:image/jpeg;base64,AAAA")).toThrow("no es un PNG");
    expect(() => pngBase64("data:,")).toThrow();
    expect(() => pngBase64(`data:image/png;base64,${"A".repeat(5_592_409)}`)).toThrow("demasiado grande");
  });

  it("sin nada dibujado ni escrito no hay firma", () => {
    expect(renderStrokes([], "#000000")).toBeNull();
    expect(renderTyped("   ", "#000000")).toBeNull();
  });
});
