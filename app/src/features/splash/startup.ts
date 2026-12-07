import { create } from "zustand";

/** Tope de espera: si algo del arranque no responde nunca, la app se muestra igual (con sus avisos). */
export const STARTUP_TIMEOUT_MS = 10_000;

interface StartupState {
  /** El arranque del frontend terminó (bien o con avisos): ya se puede mostrar la interfaz. */
  ready: boolean;
  /** La animación de inicio ya se retiró: la interfaz está a la vista. */
  shown: boolean;
}

export const useStartup = create<StartupState>(() => ({ ready: false, shown: false }));

/** Fuentes locales cargadas: al descubrir la interfaz no cambia la tipografía. */
function fontsReady(): Promise<unknown> {
  // jsdom no tiene `document.fonts`.
  const fonts = (document as Partial<Pick<Document, "fonts">>).fonts;
  return fonts ? fonts.ready : Promise.resolve();
}

/**
 * Marca el arranque como listo cuando terminan todas las tareas (cada una gestiona su propio
 * error: aquí solo se espera). El tope evita que una promesa colgada deje la app tras el telón.
 */
export async function settleStartup(tasks: Promise<unknown>[], timeoutMs = STARTUP_TIMEOUT_MS): Promise<void> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<void>((resolve) => {
    timer = setTimeout(resolve, timeoutMs);
  });
  await Promise.race([Promise.allSettled([...tasks, fontsReady()]), timeout]);
  clearTimeout(timer);
  useStartup.setState({ ready: true });
}
