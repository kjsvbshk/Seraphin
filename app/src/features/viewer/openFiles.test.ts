import { beforeEach, describe, expect, it, vi } from "vitest";

const order: string[] = [];
let handler: (p: string[]) => void = () => {};
let noticeHandler: (n: string) => void = () => {};
const openPath = vi.fn();
const pending = { files: ["C:/a.pdf"], notices: [] as string[] };

vi.mock("../../ipc/client", () => ({
  onOpenFiles: vi.fn(async (h: (p: string[]) => void) => {
    order.push("listen");
    handler = h;
    return () => {};
  }),
  onOpenNotice: vi.fn(async (h: (n: string) => void) => {
    order.push("listen-notice");
    noticeHandler = h;
    return () => {};
  }),
  takePendingFiles: vi.fn(async () => {
    order.push("take");
    return pending;
  }),
}));
vi.mock("./store", () => ({ useViewer: { getState: () => ({ openPath }) } }));

import { listenOpenFiles } from "./openFiles";
import { useNav } from "../home/nav";

beforeEach(() => {
  order.length = 0;
  openPath.mockReset();
  pending.files = ["C:/a.pdf"];
  pending.notices = [];
  useNav.setState({ screen: "home", notice: null });
});

describe("listenOpenFiles", () => {
  it("escucha antes de reclamar los pendientes y abre ambos en el visor", async () => {
    await listenOpenFiles();
    expect(order).toEqual(["listen", "listen-notice", "take"]);
    expect(openPath).toHaveBeenCalledWith("C:/a.pdf");
    expect(useNav.getState().screen).toBe("viewer");
    handler(["C:/b.pdf", "C:/c.pdf"]);
    expect(openPath).toHaveBeenCalledTimes(3);
  });
});

describe("avisos de «Abrir con»", () => {
  it("un aviso pendiente del arranque se muestra al usuario", async () => {
    pending.files = [];
    pending.notices = ["No se pueden abrir archivos de red."];
    await listenOpenFiles();
    expect(useNav.getState().notice).toBe("No se pueden abrir archivos de red.");
    expect(openPath).not.toHaveBeenCalled();
  });

  it("sigue visible aunque los archivos pendientes cambien de pantalla", async () => {
    pending.notices = ["No se pueden abrir archivos de red."];
    await listenOpenFiles();
    expect(useNav.getState().screen).toBe("viewer");
    expect(useNav.getState().notice).toBe("No se pueden abrir archivos de red.");
  });

  it("en marcha, el aviso que llega con los archivos sobrevive al cambio de pantalla", async () => {
    await listenOpenFiles();
    useNav.setState({ screen: "home", notice: null });
    noticeHandler("No se pueden abrir archivos de red.");
    handler(["C:/b.pdf"]);
    expect(useNav.getState().screen).toBe("viewer");
    expect(useNav.getState().notice).toBe("No se pueden abrir archivos de red.");
  });

  it("un aviso ajeno no acompaña a los archivos", async () => {
    await listenOpenFiles();
    useNav.setState({ screen: "home", notice: "Otra cosa." });
    handler(["C:/b.pdf"]);
    expect(useNav.getState().notice).toBeNull();
  });

  it("un aviso de una apertura anterior tampoco", async () => {
    vi.useFakeTimers();
    try {
      await listenOpenFiles();
      useNav.setState({ screen: "home", notice: null });
      noticeHandler("No se pueden abrir archivos de red.");
      vi.advanceTimersByTime(5000);
      handler(["C:/b.pdf"]);
      expect(useNav.getState().notice).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("un aviso posterior (segunda instancia) también", async () => {
    await listenOpenFiles();
    noticeHandler("No se pueden abrir archivos de red.");
    expect(useNav.getState().notice).toBe("No se pueden abrir archivos de red.");
  });
});
