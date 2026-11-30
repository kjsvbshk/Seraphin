import { describe, expect, it } from "vitest";
import { MAX_ITEMS, formatRanges, parseRanges, rangeError } from "./ranges";

describe("parseRanges (mismas reglas que Rust)", () => {
  it("mezcla, descendentes, repetidos y espacios", () => {
    expect(parseRanges("1-3, 5, 8-", 10)).toEqual([1, 2, 3, 5, 8, 9, 10]);
    expect(parseRanges("5-3", 10)).toEqual([5, 4, 3]);
    expect(parseRanges("1,1", 10)).toEqual([1, 1]);
    expect(parseRanges(" 2 - 4 ", 10)).toEqual([2, 3, 4]);
  });

  it.each(["", "  ", "0", "11", "a", "1--2", "1,,2", "-3", "1-0", "3-11", "+1", "1-2-3", "1,", "1.5", "99999999999999999999999", "4294967296"])(
    "rechaza «%s»",
    (text) => {
      expect(parseRanges(text, 10)).toBeNull();
      expect(rangeError(text, 10)).not.toBeNull();
    },
  );

  it("documento sin páginas", () => {
    expect(parseRanges("1", 0)).toBeNull();
  });

  it("acota la selección antes de reservarla", () => {
    expect(parseRanges("1-4000000000", 4_000_000_000)).toBeNull();
    expect(parseRanges("1-3000,1-3000", 4000)).toBeNull();
    expect(parseRanges(`1-${MAX_ITEMS}`, MAX_ITEMS)).toHaveLength(MAX_ITEMS);
    expect(rangeError("1-3000,1-3000", 4000)).toBe("Seleccionaste demasiadas páginas (el máximo es 5000).");
  });

  it("el mensaje cita el trozo culpable, acotado", () => {
    expect(rangeError("2, 99", 10)).toBe("«99» no es una página o rango válido; este documento tiene 10 páginas.");
    expect(rangeError("x".repeat(500), 3)?.length).toBeLessThan(200);
    expect(rangeError("1-3", 10)).toBeNull();
  });
});

describe("formatRanges", () => {
  it("comprime tramos conservando el orden", () => {
    expect(formatRanges([1, 2, 3, 5, 8, 9])).toBe("1-3, 5, 8-9");
    expect(formatRanges([5, 4, 3, 1])).toBe("5-3, 1");
    expect(formatRanges([1, 1, 2])).toBe("1, 1-2");
    expect(formatRanges([])).toBe("");
  });
});
