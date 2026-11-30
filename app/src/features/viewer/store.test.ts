import { beforeEach, describe, expect, it, vi } from "vitest";
import type { DocInfo } from "../../ipc/types";

vi.mock("../../ipc/client", async () => {
  const actual = await vi.importActual<typeof import("../../ipc/client")>("../../ipc/client");
  return { ...actual, openDocument: vi.fn(), closeDocument: vi.fn().mockResolvedValue(undefined) };
});

import { SpError, closeDocument, openDocument } from "../../ipc/client";
import { useViewer } from "./store";

const open = vi.mocked(openDocument);
const close = vi.mocked(closeDocument);

function doc(id: string, name = `${id}.pdf`): DocInfo {
  return { doc_id: id, name, page_count: 2, pages: [[595, 842], [595, 842]] };
}

beforeEach(() => {
  useViewer.getState().reset();
  open.mockReset();
  close.mockClear();
});

describe("useViewer", () => {
  it("abrir el mismo path dos veces deja una sola pestaña y la activa (sin mayúsculas ni barras)", async () => {
    open.mockResolvedValue(doc("d1"));
    await useViewer.getState().openPath("C:\\Docs\\A.pdf");
    open.mockResolvedValue(doc("d2"));
    await useViewer.getState().openPath("c:/docs/b.pdf");
    expect(useViewer.getState().activeId).toBe(useViewer.getState().tabs[1].id);
    await useViewer.getState().openPath("c:/DOCS/a.PDF");
    const s = useViewer.getState();
    expect(s.tabs).toHaveLength(2);
    expect(s.activeId).toBe(s.tabs[0].id);
    expect(open).toHaveBeenCalledTimes(2);
  });

  it("pestaña lista con la información del documento", async () => {
    open.mockResolvedValue(doc("d1", "Informe.pdf"));
    await useViewer.getState().openPath("C:\\x\\Informe.pdf");
    const t = useViewer.getState().tabs[0];
    expect(t.status).toBe("ready");
    expect(t.name).toBe("Informe.pdf");
    expect(t.page).toBe(0);
  });

  it("error password → estado password; contraseña correcta → ready; incorrecta → sigue en password con mensaje", async () => {
    open.mockRejectedValueOnce(new SpError({ code: "password", message: "Protegido", detail: null }));
    await useViewer.getState().openPath("C:\\x\\p.pdf");
    const id = useViewer.getState().tabs[0].id;
    expect(useViewer.getState().tabs[0].status).toBe("password");

    open.mockRejectedValueOnce(new SpError({ code: "password", message: "Contraseña incorrecta", detail: null }));
    await useViewer.getState().submitPassword(id, "mal");
    let t = useViewer.getState().tabs[0];
    expect(t.status).toBe("password");
    expect(t.error?.message).toBe("Contraseña incorrecta");

    open.mockResolvedValueOnce(doc("d1"));
    await useViewer.getState().submitPassword(id, "123");
    t = useViewer.getState().tabs[0];
    expect(t.status).toBe("ready");
    expect(open).toHaveBeenLastCalledWith("C:\\x\\p.pdf", "123");
  });

  it("corrupt_pdf → pestaña error con mensaje; las demás no cambian", async () => {
    open.mockResolvedValueOnce(doc("d1"));
    await useViewer.getState().openPath("C:\\a.pdf");
    open.mockRejectedValueOnce(new SpError({ code: "corrupt_pdf", message: "El archivo está dañado.", detail: null }));
    await useViewer.getState().openPath("C:\\b.pdf");
    const [a, b] = useViewer.getState().tabs;
    expect(a.status).toBe("ready");
    expect(b.status).toBe("error");
    expect(b.error?.message).toBe("El archivo está dañado.");
  });

  it("cerrar la activa activa la vecina derecha, o la izquierda si era la última", async () => {
    for (const [i, p] of ["a", "b", "c"].entries()) {
      open.mockResolvedValueOnce(doc(`d${i}`));
      await useViewer.getState().openPath(`C:\\${p}.pdf`);
    }
    const [a, b, c] = useViewer.getState().tabs;
    useViewer.getState().activate(b.id);
    useViewer.getState().close(b.id);
    expect(useViewer.getState().activeId).toBe(c.id);
    useViewer.getState().close(c.id);
    expect(useViewer.getState().activeId).toBe(a.id);
    expect(close).toHaveBeenCalledWith("d1");
    useViewer.getState().close(a.id);
    expect(useViewer.getState().activeId).toBeNull();
  });

  it("setZoom limita a 0.5–4", async () => {
    open.mockResolvedValue(doc("d1"));
    await useViewer.getState().openPath("C:\\a.pdf");
    const id = useViewer.getState().tabs[0].id;
    useViewer.getState().setZoom(id, 10);
    expect(useViewer.getState().tabs[0].zoom).toBe(4);
    useViewer.getState().setZoom(id, 0.1);
    expect(useViewer.getState().tabs[0].zoom).toBe(0.5);
    useViewer.getState().setZoom(id, "fit");
    expect(useViewer.getState().tabs[0].zoom).toBe("fit");
  });
});

describe("useViewer - carreras y reintentos", () => {
  it("cerrar una pestaña mientras carga libera el documento cuando llega", async () => {
    let resolve!: (d: DocInfo) => void;
    open.mockReturnValueOnce(new Promise<DocInfo>((r) => (resolve = r)));
    const p = useViewer.getState().openPath("C:/slow.pdf");
    useViewer.getState().close(useViewer.getState().tabs[0].id);
    expect(close).not.toHaveBeenCalled();
    resolve(doc("late"));
    await p;
    expect(useViewer.getState().tabs).toHaveLength(0);
    expect(close).toHaveBeenCalledWith("late");
  });

  it("cerrar durante submitPassword libera el documento cuando llega", async () => {
    open.mockRejectedValueOnce(new SpError({ code: "password", message: "Protegido", detail: null }));
    await useViewer.getState().openPath("C:/p.pdf");
    const id = useViewer.getState().tabs[0].id;
    let resolve!: (d: DocInfo) => void;
    open.mockReturnValueOnce(new Promise<DocInfo>((r) => (resolve = r)));
    const p = useViewer.getState().submitPassword(id, "123");
    useViewer.getState().close(id);
    resolve(doc("late2"));
    await p;
    expect(useViewer.getState().tabs).toHaveLength(0);
    expect(close).toHaveBeenCalledWith("late2");
  });

  it("abrir de nuevo una pestaña en error reintenta la apertura", async () => {
    open.mockRejectedValueOnce(new SpError({ code: "corrupt_pdf", message: "Dañado", detail: null }));
    await useViewer.getState().openPath("C:/x.pdf");
    expect(useViewer.getState().tabs[0].status).toBe("error");
    open.mockResolvedValueOnce(doc("ok"));
    await useViewer.getState().openPath("C:/x.pdf");
    expect(useViewer.getState().tabs).toHaveLength(1);
    expect(useViewer.getState().tabs[0].status).toBe("ready");
    expect(useViewer.getState().tabs[0].error).toBeUndefined();
  });
});
