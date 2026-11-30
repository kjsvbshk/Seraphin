/** Texto de THIRD_PARTY_LICENSES.md, empaquetado como recurso estático (se carga solo al abrirlo). */
export async function loadLicenses(): Promise<string> {
  const mod = await import("../../../../THIRD_PARTY_LICENSES.md?raw");
  return mod.default;
}
