import { beforeEach, describe, expect, it, vi } from "vitest";

const open = vi.fn();
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: (...a: unknown[]) => open(...a) }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: vi.fn() }));

import { pickCertificate, pickTraineddata } from "./native";

beforeEach(() => open.mockReset());

describe("pickTraineddata", () => {
  it("abre el selector con el filtro traineddata y un solo archivo", async () => {
    open.mockResolvedValue("C:/m/por.traineddata");
    await expect(pickTraineddata()).resolves.toBe("C:/m/por.traineddata");
    expect(open).toHaveBeenCalledWith(
      expect.objectContaining({
        multiple: false,
        directory: false,
        filters: [{ name: "Modelo de idioma", extensions: ["traineddata"] }],
      }),
    );
  });

  it("devuelve null si se cancela", async () => {
    open.mockResolvedValue(null);
    await expect(pickTraineddata()).resolves.toBeNull();
  });
});

describe("pickCertificate", () => {
  it("abre el selector solo con .pfx y .p12 y un solo archivo", async () => {
    open.mockResolvedValue("C:/c/mio.pfx");
    await expect(pickCertificate()).resolves.toBe("C:/c/mio.pfx");
    expect(open).toHaveBeenCalledWith(
      expect.objectContaining({
        multiple: false,
        directory: false,
        filters: [{ name: "Certificado con clave privada (.pfx, .p12)", extensions: ["pfx", "p12"] }],
      }),
    );
  });

  it("devuelve null si se cancela", async () => {
    open.mockResolvedValue(null);
    await expect(pickCertificate()).resolves.toBeNull();
  });
});
