import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/client", async (original) => ({
  ...(await original<typeof import("../../ipc/client")>()),
  openDocument: vi.fn(),
  closeDocument: vi.fn(async () => undefined),
}));

import { SpError, closeDocument, openDocument } from "../../ipc/client";
import type { DocInfo } from "../../ipc/types";
import { useOrganize } from "./store";

let n = 0;
const doc = (path: string, pages = 3): DocInfo => ({
  doc_id: `doc-${++n}`,
  name: path,
  page_count: pages,
  pages: Array.from({ length: pages }, () => [595, 842] as [number, number]),
});
const flush = () => new Promise<void>((r) => setTimeout(r, 0));
const S = () => useOrganize.getState();
const protectedError = () => new SpError({ code: "password", message: "El PDF está protegido.", detail: null });

beforeEach(() => {
  S().reset();
  n = 0;
  vi.mocked(openDocument).mockReset().mockImplementation(async (p) => doc(p));
  vi.mocked(closeDocument).mockClear();
});

describe("useOrganize", () => {
  it("unir: añade sin repetir, cuenta las páginas y cierra cada documento enseguida", async () => {
    S().activate("merge");
    S().add("merge", ["C:/a.pdf", "C:/b.pdf"]);
    S().add("merge", ["c:/A.PDF"]);
    await flush();
    expect(S().lists.merge.map((i) => [i.path, i.status, i.pageCount])).toEqual([
      ["C:/a.pdf", "ready", 3],
      ["C:/b.pdf", "ready", 3],
    ]);
    expect(vi.mocked(closeDocument).mock.calls.map((c) => c[0])).toEqual(["doc-1", "doc-2"]);
    expect(S().lists.merge.every((i) => i.docId === undefined)).toBe(true);
  });

  it("extraer: un solo archivo, abierto mientras la pantalla está; sustituir y salir lo cierran", async () => {
    S().activate("extract-pages");
    S().add("extract-pages", ["C:/a.pdf", "C:/b.pdf"]);
    await flush();
    expect(S().lists["extract-pages"]).toHaveLength(1);
    expect(S().lists["extract-pages"][0].docId).toBe("doc-1");
    expect(closeDocument).not.toHaveBeenCalled();
    S().add("extract-pages", ["C:/c.pdf"]);
    await flush();
    expect(closeDocument).toHaveBeenCalledWith("doc-1");
    expect(S().lists["extract-pages"][0]).toMatchObject({ path: "C:/c.pdf", docId: "doc-2" });
    S().release("extract-pages");
    expect(closeDocument).toHaveBeenCalledWith("doc-2");
    expect(S().lists["extract-pages"][0].docId).toBeUndefined();
    S().activate("extract-pages");
    await flush();
    expect(S().lists["extract-pages"][0].docId).toBe("doc-3");
  });

  it("quitar mientras se abre: el documento se cierra al llegar", async () => {
    let resolve!: (d: DocInfo) => void;
    vi.mocked(openDocument).mockImplementationOnce(() => new Promise<DocInfo>((r) => (resolve = r)));
    S().activate("delete-pages");
    S().add("delete-pages", ["C:/a.pdf"]);
    await flush();
    S().remove("delete-pages", S().lists["delete-pages"][0].id);
    resolve(doc("a"));
    await flush();
    expect(closeDocument).toHaveBeenCalledWith("doc-1");
    expect(S().lists["delete-pages"]).toEqual([]);
  });

  it("contraseña: se pide, se reintenta y solo se guarda si abre", async () => {
    vi.mocked(openDocument).mockRejectedValueOnce(protectedError()).mockRejectedValueOnce(protectedError());
    S().activate("split");
    S().add("split", ["C:/s.pdf"]);
    await flush();
    const id = S().lists.split[0].id;
    expect(S().lists.split[0]).toMatchObject({ status: "password", error: undefined });
    await S().submitPassword("split", id, "mala");
    expect(S().lists.split[0]).toMatchObject({ status: "password", error: "El PDF está protegido." });
    expect(S().lists.split[0].password).toBeUndefined();
    await S().submitPassword("split", id, "buena");
    expect(openDocument).toHaveBeenLastCalledWith("C:/s.pdf", "buena");
    expect(S().lists.split[0]).toMatchObject({ status: "ready", password: "buena" });
    S().remove("split", id);
    expect(JSON.stringify(S().lists)).not.toContain("buena");
  });

  it("al volver a la pantalla se reabre con la contraseña guardada", async () => {
    vi.mocked(openDocument).mockRejectedValueOnce(protectedError());
    S().activate("extract-pages");
    S().add("extract-pages", ["C:/s.pdf"]);
    await flush();
    await S().submitPassword("extract-pages", S().lists["extract-pages"][0].id, "buena");
    S().release("extract-pages");
    S().activate("extract-pages");
    await flush();
    expect(openDocument).toHaveBeenCalledTimes(3);
    expect(openDocument).toHaveBeenLastCalledWith("C:/s.pdf", "buena");
  });

  it("un fallo de apertura queda en el archivo con su mensaje", async () => {
    vi.mocked(openDocument).mockRejectedValueOnce(new SpError({ code: "corrupt_pdf", message: "El archivo está dañado.", detail: null }));
    S().add("merge", ["C:/x.pdf"]);
    await flush();
    expect(S().lists.merge[0]).toMatchObject({ status: "error", error: "El archivo está dañado." });
  });

  const held = () => {
    let resolve!: (d: DocInfo) => void;
    vi.mocked(openDocument).mockImplementationOnce(() => new Promise<DocInfo>((r) => (resolve = r)));
    return (d: DocInfo) => resolve(d);
  };

  it("salir y volver mientras se reabre: el documento acaba abierto", async () => {
    S().activate("organize");
    S().add("organize", ["C:/a.pdf"]);
    await flush();
    S().release("organize");
    const finish = held();
    S().activate("organize");
    await flush();
    S().release("organize");
    S().activate("organize");
    finish({ ...doc("a"), doc_id: "lento" });
    await flush();
    expect(S().lists.organize[0].docId).toBe("lento");
    expect(openDocument).toHaveBeenCalledTimes(2);
  });

  it("primera apertura en vuelo al salir y volver: queda abierto y se abre una sola vez", async () => {
    const finish = held();
    S().activate("organize");
    S().add("organize", ["C:/a.pdf"]);
    await flush();
    S().release("organize");
    S().activate("organize");
    finish(doc("a"));
    await flush();
    expect(openDocument).toHaveBeenCalledTimes(1);
    expect(S().lists.organize[0].docId).toBe("doc-1");
    expect(closeDocument).not.toHaveBeenCalled();
  });

  it("la activación doble de StrictMode abre cada documento una sola vez", async () => {
    S().activate("organize");
    S().add("organize", ["C:/a.pdf", "C:/b.pdf"]);
    await flush();
    S().release("organize");
    vi.mocked(openDocument).mockClear();
    vi.mocked(closeDocument).mockClear();
    S().activate("organize");
    S().release("organize");
    S().activate("organize");
    await flush();
    expect(openDocument).toHaveBeenCalledTimes(2);
    expect(closeDocument).not.toHaveBeenCalled();
    expect(S().lists.organize.every((i) => i.docId !== undefined)).toBe(true);
  });

  it("si se sale antes de que toque reabrir, no se abre nada", async () => {
    S().activate("organize");
    S().add("organize", ["C:/a.pdf"]);
    await flush();
    S().release("organize");
    vi.mocked(openDocument).mockClear();
    S().activate("organize");
    S().release("organize");
    await flush();
    expect(openDocument).not.toHaveBeenCalled();
  });

  it("las pantallas del editor cierran su documento al salir: ninguno queda abierto detrás", async () => {
    const lists = ["edit", "sign", "redact", "annotate", "crop"] as const;
    for (const list of lists) {
      S().activate(list);
      S().add(list, [`C:/${list}.pdf`]);
    }
    await flush();
    const opened = lists.map((list) => S().lists[list][0]?.docId);
    expect(opened.every(Boolean)).toBe(true);
    for (const list of lists) S().release(list);
    expect(vi.mocked(closeDocument).mock.calls.map((c) => c[0]).sort()).toEqual([...opened].sort());
    expect(lists.map((list) => S().lists[list][0]?.docId)).toEqual(lists.map(() => undefined));
  });

  it("add dice cuántos ya estaban en la lista", async () => {
    expect(S().add("organize", ["C:/a.pdf"])).toBe(0);
    expect(S().add("organize", ["c:/A.PDF", "C:/b.pdf", "C:/b.pdf"])).toBe(2);
    await flush();
  });

  it("reordena", async () => {
    S().add("merge", ["a.pdf", "b.pdf", "c.pdf"]);
    await flush();
    const ids = () => S().lists.merge.map((i) => i.path);
    S().move("merge", S().lists.merge[2].id, 0);
    expect(ids()).toEqual(["c.pdf", "a.pdf", "b.pdf"]);
    S().move("merge", S().lists.merge[0].id, 9);
    expect(ids()).toEqual(["c.pdf", "a.pdf", "b.pdf"]);
  });
});
