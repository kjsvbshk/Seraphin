import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { isDirty, useEditor, type EditorElement } from "./store";

const rect = (x: number): EditorElement => ({ type: "rect", at: { x, y: 0, w: 10, h: 10 }, stroke: "#000000", fill: null, width: 1 });
const s = () => useEditor.getState();
const xs = () => s().items.map((i) => (i.element.type === "rect" ? i.element.at.x : -1));

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(0);
  s().reset();
});
afterEach(() => vi.useRealTimers());

/** Deja pasar el tiempo que separa dos gestos. */
const pause = () => vi.advanceTimersByTime(1000);

describe("historial", () => {
  it("deshace y rehace añadir, cambiar y borrar", () => {
    const a = s().add(1, rect(1));
    pause();
    s().update(a, rect(2));
    pause();
    s().remove(a);
    expect(xs()).toEqual([]);
    s().undo();
    expect(xs()).toEqual([2]);
    s().undo();
    expect(xs()).toEqual([1]);
    s().undo();
    expect(xs()).toEqual([]);
    expect(s().past).toHaveLength(0);
    s().undo();
    expect(xs()).toEqual([]);
    s().redo();
    s().redo();
    expect(xs()).toEqual([2]);
    s().redo();
    s().redo();
    expect(xs()).toEqual([]);
  });

  it("un cambio nuevo olvida lo que se podía rehacer", () => {
    const a = s().add(1, rect(1));
    pause();
    s().update(a, rect(2));
    s().undo();
    expect(s().future).toHaveLength(1);
    pause();
    s().update(a, rect(3));
    expect(s().future).toHaveLength(0);
    s().redo();
    expect(xs()).toEqual([3]);
  });

  it("un arrastre (cambios seguidos del mismo elemento) es un solo paso", () => {
    const a = s().add(1, rect(1));
    pause();
    for (let x = 2; x <= 50; x++) {
      vi.advanceTimersByTime(16);
      s().update(a, rect(x));
    }
    expect(xs()).toEqual([50]);
    s().undo();
    expect(xs()).toEqual([1]);
    s().redo();
    expect(xs()).toEqual([50]);
  });

  it("un arrastre con una pausa larga sigue siendo un paso; al soltar, el gesto termina", () => {
    const a = s().add(1, rect(1));
    pause();
    s().beginGesture(a);
    s().update(a, rect(2));
    pause();
    s().update(a, rect(3));
    s().endGesture();
    s().update(a, rect(4));
    s().undo();
    expect(xs()).toEqual([3]);
    s().undo();
    expect(xs()).toEqual([1]);
  });

  it("lo que no cambia nada no es un paso ni ensucia", () => {
    const a = s().add(1, rect(1));
    s().undo();
    s().redo();
    const before = { revision: s().revision, past: s().past.length, future: s().future.length };
    s().undo();
    s().redo();
    s().update(a, rect(1));
    s().setLocked(a, false);
    s().remove("no-existe");
    expect({ revision: s().revision - 2, past: s().past.length, future: s().future.length }).toEqual(before);
  });

  it("dos gestos separados son dos pasos; otro elemento también corta", () => {
    const a = s().add(1, rect(1));
    pause();
    s().update(a, rect(2));
    pause();
    s().update(a, rect(3));
    s().undo();
    expect(xs()).toEqual([2]);
    s().redo();
    const b = s().add(1, rect(9));
    s().update(a, rect(4));
    s().update(b, rect(8));
    s().undo();
    expect(xs()).toEqual([4, 9]);
  });

  it("deshacer cuenta como cambio sin aplicar y quita la selección de lo que ya no está", () => {
    const a = s().add(1, rect(1));
    s().markApplied(s().revision);
    expect(s().selectedId).toBe(a);
    s().undo();
    expect(s().revision).not.toBe(s().applied);
    expect(s().selectedId).toBeNull();
  });

  it("cambiar de documento o descartar vacía el historial; salir, también el portapapeles", () => {
    const a = s().add(1, rect(1));
    s().copy(a);
    s().clearItems();
    expect([s().past.length, s().future.length]).toEqual([0, 0]);
    expect(s().clipboard).not.toBeNull();
    s().add(1, rect(1));
    s().guard(() => undefined);
    s().confirmDiscard();
    expect(s().past).toHaveLength(0);
    s().reset();
    expect(s().clipboard).toBeNull();
  });
});

describe("portapapeles, orden y bloqueo", () => {
  it("copiar guarda el elemento; cortar además lo quita (y se puede deshacer)", () => {
    const a = s().add(1, rect(1));
    s().copy(a);
    expect(s().clipboard?.element).toEqual(rect(1));
    expect(xs()).toEqual([1]);
    pause();
    s().cut(a);
    expect(xs()).toEqual([]);
    expect(s().clipboard?.element).toEqual(rect(1));
    s().undo();
    expect(xs()).toEqual([1]);
  });

  it("traer al frente y enviar al fondo cambian el orden de pintado", () => {
    const a = s().add(1, rect(1));
    s().add(1, rect(2));
    const c = s().add(1, rect(3));
    s().toFront(a);
    expect(xs()).toEqual([2, 3, 1]);
    s().toBack(c);
    expect(xs()).toEqual([3, 2, 1]);
    const before = s().revision;
    s().toBack(c);
    // Ya estaba al fondo: no es un cambio.
    expect(s().revision).toBe(before);
    s().undo();
    expect(xs()).toEqual([2, 3, 1]);
  });

  it("bloquear marca el elemento y se deshace", () => {
    const a = s().add(1, rect(1));
    s().setLocked(a, true);
    expect(s().items[0].locked).toBe(true);
    s().undo();
    expect(s().items[0].locked).toBeFalsy();
  });
});

describe("páginas de la copia", () => {
  const pages = () => s().items.map((i) => i.page);

  it("quitar una página se lleva sus elementos y renumera; deshacer lo devuelve todo", () => {
    s().add(1, rect(1));
    s().add(2, rect(2));
    s().add(3, rect(3));
    // De tres páginas, fuera la segunda.
    s().setLayout([{ source: 1 }, { source: 3 }], [1, 3]);
    expect(xs()).toEqual([1, 3]);
    expect(pages()).toEqual([1, 2]);
    expect(s().layout).toEqual([{ source: 1 }, { source: 3 }]);
    s().undo();
    expect(xs()).toEqual([1, 2, 3]);
    expect(pages()).toEqual([1, 2, 3]);
    expect(s().layout).toBeNull();
    s().redo();
    expect(pages()).toEqual([1, 2]);
    expect(s().layout).toHaveLength(2);
  });

  it("mover y añadir páginas lleva cada elemento a su página nueva", () => {
    s().add(1, rect(1));
    s().add(2, rect(2));
    // Una en blanco delante y las dos cambiadas de orden.
    s().setLayout([{ blank: [300, 200] }, { source: 2 }, { source: 1 }], [0, 2, 1]);
    expect(pages()).toEqual([3, 2]);
  });

  it("cambiar solo las páginas ya es un cambio sin guardar; salir lo olvida", () => {
    expect(isDirty(s())).toBe(false);
    s().setLayout([{ source: 2 }, { source: 1 }], [2, 1]);
    expect(isDirty(s())).toBe(true);
    s().markApplied(s().revision);
    expect(isDirty(s())).toBe(false);
    s().clearItems();
    expect(s().layout).toBeNull();
  });

  it("duplicar una página duplica lo que lleva encima, con otro id", () => {
    const a = s().add(1, rect(1));
    s().add(2, rect(2));
    s().setLayout([{ source: 1 }, { source: 1 }, { source: 2 }], [1, 1, 2]);
    expect(xs()).toEqual([1, 1, 2]);
    expect(pages()).toEqual([1, 2, 3]);
    const ids = s().items.map((i) => i.id);
    expect(ids[0]).toBe(a);
    expect(new Set(ids).size).toBe(3);
    s().undo();
    expect(pages()).toEqual([1, 2]);
  });

  it("quitar la página del elemento elegido quita la selección", () => {
    const a = s().add(2, rect(1));
    expect(s().selectedId).toBe(a);
    s().setLayout([{ source: 1 }], [1]);
    expect(s().selectedId).toBeNull();
  });
});
