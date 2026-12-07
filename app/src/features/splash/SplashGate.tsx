import { useCallback, useState, type ReactNode } from "react";
import { SplashScreen } from "./SplashScreen";
import { useStartup } from "./startup";

/**
 * Monta la app bajo la animación de inicio. Vive en la raíz (`main.tsx`), fuera de la
 * navegación: se muestra una vez por arranque. Mientras dura, la interfaz está `inert`
 * (ni ratón ni teclado llegan a ella).
 */
export function SplashGate({ children }: { children: ReactNode }) {
  const ready = useStartup((s) => s.ready);
  const [done, setDone] = useState(false);
  const finish = useCallback(() => {
    setDone(true);
    useStartup.setState({ shown: true });
  }, []);

  return (
    <>
      <div className="h-full" inert={!done}>
        {children}
      </div>
      {!done && <SplashScreen ready={ready} onDone={finish} />}
    </>
  );
}
