import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
const listen = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: (...a: unknown[]) => listen(...a) }));

import {
  SpError,
  cancelJob,
  closeDocument,
  getCapabilities,
  imageThumbnail,
  onJobEvent,
  onOpenNotice,
  openDocument,
  openPath,
  pageUrl,
  refreshEngines,
  importOcrLanguage,
  listAnnotations,
  ocrLanguages,
  pageBlocks,
  pageText,
  pageTextRects,
  removeOcrLanguage,
  revealInFolder,
  cleanSignaturePhoto,
  saveSignatureImage,
  setUnsavedChanges,
  closeDiscardingChanges,
  onCloseRequested,
  submitJob,
  takePendingFiles,
  textStatus,
} from "./client";
import type { DocInfo, JobEvent, JobSpec } from "./types";

beforeEach(() => {
  invoke.mockReset();
  listen.mockReset();
});

describe("openDocument", () => {
  it("devuelve DocInfo y pasa los argumentos con nombre", async () => {
    const info: DocInfo = {
      doc_id: "6f1c2b1e-0000-4000-8000-000000000000",
      name: "a.pdf",
      page_count: 2,
      pages: [
        [595, 842],
        [595, 842],
      ],
    };
    invoke.mockResolvedValue(info);
    await expect(openDocument("C:/a.pdf")).resolves.toEqual(info);
    expect(invoke).toHaveBeenCalledWith("open_document", { path: "C:/a.pdf", password: null });
  });

  it("lanza SpError con code password", async () => {
    invoke.mockRejectedValue({ code: "password", message: "Este PDF está protegido con contraseña.", detail: null });
    const err = await openDocument("C:/p.pdf").catch((e: unknown) => e);
    expect(err).toBeInstanceOf(SpError);
    expect((err as SpError).code).toBe("password");
    expect((err as SpError).message).toBe("Este PDF está protegido con contraseña.");
    expect((err as SpError).detail).toBeNull();
  });

  it("conserva detail y engine", async () => {
    invoke.mockRejectedValue({ code: "engine_failed", message: "La conversión falló.", detail: "x", engine: "image" });
    const err = (await openDocument("C:/p.pdf").catch((e: unknown) => e)) as SpError;
    expect(err.engine).toBe("image");
    expect(err.detail).toBe("x");
  });

  it("convierte errores no estructurados en SpError genérico", async () => {
    invoke.mockRejectedValue("command not found");
    const err = (await openDocument("C:/p.pdf").catch((e: unknown) => e)) as SpError;
    expect(err).toBeInstanceOf(SpError);
    expect(err.code).toBe("io");
    expect(err.message).toBe("No se pudo completar la operación.");
    expect(err.detail).toBe("command not found");
  });
});

describe("otros comandos", () => {
  it("closeDocument / cancelJob / revealInFolder / openPath", async () => {
    invoke.mockResolvedValue(undefined);
    await closeDocument("d");
    await cancelJob("j");
    await revealInFolder("C:/a.pdf");
    await openPath("C:/a.pdf");
    expect(invoke.mock.calls).toEqual([
      ["close_document", { docId: "d" }],
      ["cancel_job", { id: "j" }],
      ["reveal_in_folder", { path: "C:/a.pdf" }],
      ["open_path", { path: "C:/a.pdf" }],
    ]);
  });

  it("submitJob devuelve el id", async () => {
    invoke.mockResolvedValue("job-1");
    const spec: JobSpec = { tool: "convert", inputs: ["C:/a.pdf"], options: { to: "png" }, output: "next_to_input" };
    await expect(submitJob(spec)).resolves.toBe("job-1");
    expect(invoke).toHaveBeenCalledWith("submit_job", { spec });
  });
});

describe("eventos y protocolo", () => {
  it("onJobEvent escucha job://event y entrega el payload", async () => {
    const unlisten = vi.fn();
    listen.mockImplementation((_name: string, cb: (e: { payload: JobEvent }) => void) => {
      cb({ payload: { kind: "cancelled", id: "j" } });
      return Promise.resolve(unlisten);
    });
    const seen: JobEvent[] = [];
    const un = await onJobEvent((e) => seen.push(e));
    expect(listen.mock.calls[0]?.[0]).toBe("job://event");
    expect(seen).toEqual([{ kind: "cancelled", id: "j" }]);
    expect(un).toBe(unlisten);
  });

  it("pageUrl apunta al protocolo spdf", () => {
    expect(pageUrl("abc", 3, 900)).toBe("http://spdf.localhost/page/abc/3?w=900");
    expect(pageUrl("abc", 0, 900.6)).toBe("http://spdf.localhost/page/abc/0?w=901");
  });
});

describe("imageThumbnail", () => {
  it("pide la miniatura con nombres de argumento camelCase", async () => {
    invoke.mockResolvedValue("data:image/png;base64,AAA");
    await expect(imageThumbnail("C:/a.jpg", 96)).resolves.toBe("data:image/png;base64,AAA");
    expect(invoke).toHaveBeenCalledWith("image_thumbnail", { path: "C:/a.jpg", maxPx: 96 });
  });
});

describe("saveSignatureImage", () => {
  it("manda el base64 y devuelve la ruta temporal", async () => {
    invoke.mockResolvedValue("C:/tmp/firma.png");
    await expect(saveSignatureImage("AAAA")).resolves.toBe("C:/tmp/firma.png");
    expect(invoke).toHaveBeenCalledWith("save_signature_image", { pngBase64: "AAAA" });
  });
});

describe("cleanSignaturePhoto", () => {
  it("manda la ruta y los ajustes, y devuelve la firma limpia", async () => {
    const cleaned = { data_url: "data:image/png;base64,AAA", width: 10, height: 5 };
    invoke.mockResolvedValue(cleaned);
    await expect(cleanSignaturePhoto("C:/foto.jpg", 70, "blue")).resolves.toEqual(cleaned);
    expect(invoke).toHaveBeenCalledWith("clean_signature_photo", { path: "C:/foto.jpg", sensitivity: 70, ink: "blue" });
  });
});

describe("cerrar con cambios", () => {
  it("avisa a Rust, cierra descartando y escucha app://close-requested", async () => {
    invoke.mockResolvedValue(undefined);
    await setUnsavedChanges(true);
    await closeDiscardingChanges();
    expect(invoke.mock.calls).toEqual([["set_unsaved_changes", { unsaved: true }], ["close_discarding_changes", undefined]]);
    listen.mockImplementation((_n: string, cb: (e: { payload: null }) => void) => {
      cb({ payload: null });
      return Promise.resolve(() => {});
    });
    let asked = 0;
    await onCloseRequested(() => asked++);
    expect(listen.mock.calls[0]?.[0]).toBe("app://close-requested");
    expect(asked).toBe(1);
  });
});

describe("capacidades y arranque", () => {
  it("getCapabilities y refreshEngines invocan sus comandos", async () => {
    const caps = { sources: ["png"], targets: ["pdf"], pairs: [], engines: [] };
    invoke.mockResolvedValue(caps);
    await expect(getCapabilities()).resolves.toEqual(caps);
    await expect(refreshEngines()).resolves.toEqual(caps);
    expect(invoke.mock.calls.map((c) => c[0])).toEqual(["get_capabilities", "refresh_engines"]);
  });

  it("takePendingFiles devuelve archivos y avisos", async () => {
    invoke.mockResolvedValue({ files: ["C:/a.pdf"], notices: ["No se pueden abrir archivos de red."] });
    await expect(takePendingFiles()).resolves.toEqual({
      files: ["C:/a.pdf"],
      notices: ["No se pueden abrir archivos de red."],
    });
    expect(invoke).toHaveBeenCalledWith("take_pending_files", undefined);
  });

  it("onOpenNotice escucha app://open-notice", async () => {
    listen.mockImplementation((_n: string, cb: (e: { payload: string }) => void) => {
      cb({ payload: "aviso" });
      return Promise.resolve(() => {});
    });
    const seen: string[] = [];
    await onOpenNotice((n) => seen.push(n));
    expect(listen.mock.calls[0]?.[0]).toBe("app://open-notice");
    expect(seen).toEqual(["aviso"]);
  });
});

describe("textStatus", () => {
  it("invoca text_status con ruta y contraseña nula por defecto", async () => {
    invoke.mockResolvedValue({ page_count: 2, pages_without_text: [1] });
    await expect(textStatus("C:/a.pdf")).resolves.toEqual({ page_count: 2, pages_without_text: [1] });
    expect(invoke).toHaveBeenCalledWith("text_status", { path: "C:/a.pdf", password: null });
  });

  it("pasa la contraseña", async () => {
    invoke.mockResolvedValue({ page_count: 1, pages_without_text: [] });
    await textStatus("C:/a.pdf", "123");
    expect(invoke).toHaveBeenCalledWith("text_status", { path: "C:/a.pdf", password: "123" });
  });

  it("lanza SpError con code password", async () => {
    invoke.mockRejectedValue({ code: "password", message: "Este PDF está protegido con contraseña.", detail: null });
    const err = await textStatus("C:/p.pdf").catch((e: unknown) => e);
    expect(err).toBeInstanceOf(SpError);
    expect((err as SpError).code).toBe("password");
  });
});

describe("ocrLanguages", () => {
  it("invoca ocr_languages sin argumentos", async () => {
    const langs = [{ code: "spa", name: "Español", source: "bundled" }];
    invoke.mockResolvedValue(langs);
    await expect(ocrLanguages()).resolves.toEqual(langs);
    expect(invoke).toHaveBeenCalledWith("ocr_languages", undefined);
  });
});

describe("importOcrLanguage / removeOcrLanguage", () => {
  it("invoca import_ocr_language con la ruta", async () => {
    const langs = [{ code: "por", name: "Portugués", source: "user" }];
    invoke.mockResolvedValue(langs);
    await expect(importOcrLanguage("C:/m/por.traineddata")).resolves.toEqual(langs);
    expect(invoke).toHaveBeenCalledWith("import_ocr_language", { path: "C:/m/por.traineddata" });
  });

  it("invoca remove_ocr_language con el código", async () => {
    invoke.mockResolvedValue([]);
    await removeOcrLanguage("por");
    expect(invoke).toHaveBeenCalledWith("remove_ocr_language", { code: "por" });
  });

  it("propaga el mensaje de error de Rust", async () => {
    invoke.mockRejectedValue({
      code: "unsupported",
      message: "Este formato no está soportado.",
      detail: "El archivo no es un modelo de idioma válido.",
      user_detail: true,
    });
    const err = await importOcrLanguage("C:/m/deu.traineddata").catch((e: unknown) => e);
    expect(err).toBeInstanceOf(SpError);
    expect((err as SpError).userDetail).toBe(true);
  });
});

describe("listAnnotations / pageTextRects", () => {
  it("invocan sus comandos con la ruta, la contraseña y la página", async () => {
    invoke.mockResolvedValue([]);
    await listAnnotations("C:/a.pdf");
    expect(invoke).toHaveBeenCalledWith("list_annotations", { path: "C:/a.pdf", password: null });
    await pageTextRects("C:/a.pdf", 3, "clave");
    expect(invoke).toHaveBeenCalledWith("page_text_rects", { path: "C:/a.pdf", password: "clave", page: 3 });
  });
});

describe("pageBlocks", () => {
  it("invoca page_blocks con el documento y la página (base 0)", async () => {
    invoke.mockResolvedValueOnce({ blocks: [], truncated: false, rotated: false });
    await expect(pageBlocks("doc-1", 4)).resolves.toEqual({ blocks: [], truncated: false, rotated: false });
    expect(invoke).toHaveBeenCalledWith("page_blocks", { docId: "doc-1", page: 4 });
  });
});

describe("pageText", () => {
  it("invoca page_text con el documento y la página (base 0)", async () => {
    invoke.mockResolvedValue({ lines: [], truncated: false });
    await expect(pageText("doc-1", 4)).resolves.toEqual({ lines: [], truncated: false });
    expect(invoke).toHaveBeenCalledWith("page_text", { docId: "doc-1", page: 4 });
  });
});
