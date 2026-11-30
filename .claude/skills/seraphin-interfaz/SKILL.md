---
name: seraphin-interfaz
description: Úsala cuando construyas o estilices interfaz de una app Seraphin — layouts, paneles, barras, botones, inputs, sliders, toggles, tarjetas, modales, menús, tema claro/oscuro — con Tailwind/CSS/React o cualquier framework. Keywords: UI, chrome, componentes, design system, dark mode, panel, toolbar.
---

# Seraphin · Interfaz

**Requiere:** seraphin-marca (colores, tipografía, tokens en `seraphin-marca/tokens.css`).

## Principio

Herramienta de trabajo seria: **chrome oscuro, neutro y denso**, con leve tinte cálido.
El contenido (lo que el usuario crea) es el protagonista; la interfaz se retira. El **vino
aparece solo para señalar**: estado activo, foco, hover de borde, acción principal. La
crema aparece en el nombre de marca y en títulos de sección.

Si una pantalla tiene más de ~10 % de superficie vino, está mal.

## Superficies (de fondo a frente)

| Capa | Token | Uso |
|---|---|---|
| Fondo | `bg-app-bg` | Lienzo general, zona de trabajo |
| Panel | `bg-app-panel` | Barras, sidebars, tarjetas de sección, menús flotantes |
| Card | `bg-app-card` | Inputs, botones secundarios, chips, controles |
| Línea | `border-app-line` | Todos los bordes y divisores de 1 px |

Jerarquía por **capas de gris + bordes de 1 px**, no por sombras. Sombra solo en lo que
flota (`shadow-xl` en menús desplegables y modales).

## Texto

- Principal `text-app-text`, secundario y pistas `text-app-muted` (sin bajarle la
  opacidad: con /70 cae por debajo de AA).
- **Título de página**: `font-display text-[28px] font-extrabold tracking-[-0.035em]`
  con una palabra en `font-serif italic font-medium` color `brand-cream` («Ajustes de *cuenta*»),
  seguido de una línea `text-sm text-app-muted`.
- Base `text-sm`; controles densos `text-xs` y `text-[10px]`.
- **Etiqueta de campo**: `text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted`.
- **Título de sección/tarjeta**: `text-[11px] font-bold uppercase tracking-[0.14em] text-brand-cream-lo`.
- **Subtítulo de marca en cabecera**: `text-[10px] uppercase tracking-[0.18em] text-app-muted`.
- Números: siempre `tabular-nums`.
- Atajos de teclado: `<code>` con `rounded bg-app-card px-1 text-[10px] text-app-muted`.

## Radios

`rounded` (4px) botones pequeños · `rounded-md` inputs, menús · `rounded-lg` tarjetas y
contenedores segmentados. Isotipo en cabecera: `rounded-[5px]`. `rounded-full` solo
para interruptores (switch), puntos, pastillas de progreso y scrollbars.

## Recetas (Tailwind)

```jsx
// Cabecera de app
<header className="flex items-center gap-2.5 border-b border-app-line bg-app-panel px-4 py-2">
  <img src="/favicon.svg" className="h-6 w-6 rounded-[5px]" alt="" />
  <span className="text-base font-bold tracking-tight text-brand-cream">Seraphin</span>
  <span className="text-[10px] uppercase tracking-[0.18em] text-app-muted">Editor</span>
</header>

// Input / select / textarea
const inputCls = "w-full rounded-md border border-app-line bg-app-card px-2.5 py-1.5 text-sm text-app-text outline-none focus:border-brand-wine-hi";

// Botones: misma caja para primario y secundario (alinean en una barra de acciones)
const btn = "rounded-md border px-3 py-1.5 text-xs font-semibold";
// Secundario
<button className={`${btn} border-app-line bg-app-card text-app-text hover:border-brand-wine-hi`}>
// Primario (acción principal, uno por vista)
<button className={`${btn} border-brand-wine bg-brand-wine text-brand-onwine hover:bg-brand-wine-hi active:bg-brand-wine-lo`}>
// Botón compacto de barra de herramientas: rounded px-1.5 py-1 text-[10px], resto igual al secundario

// Interruptor (switch) — para ajustes on/off fuera de listas densas
<button role="switch" aria-checked={on}
  className={"relative h-5 w-9 rounded-full border transition-colors " +
    (on ? "border-brand-wine bg-brand-wine" : "border-app-line bg-app-card")}>
  <span className={"absolute top-0.5 h-3.5 w-3.5 rounded-full transition-all " +
    (on ? "left-[18px] bg-brand-onwine" : "left-0.5 bg-app-muted")} />
</button>

// Navegación lateral
<nav className="w-56 border-r border-app-line bg-app-panel p-3">
  {/* grupo: estilo de etiqueta de campo; ítem: */}
  <a className={"block rounded-md px-2.5 py-1.5 text-sm " +
    (active ? "bg-brand-wine text-brand-onwine" : "text-app-muted hover:text-app-text")} />
</nav>

// Tarjeta de sección
<section className="rounded-lg border border-app-line bg-app-panel p-3">
  <h3 className="mb-3 text-[11px] font-bold uppercase tracking-[0.14em] text-brand-cream-lo">Fondo</h3>
  <div className="space-y-3">{/* campos */}</div>
</section>

// Control segmentado (pestañas, opciones excluyentes)
<div className="flex gap-1 rounded-lg border border-app-line bg-app-card p-1">
  <button className={"flex-1 rounded-md px-3 py-1.5 text-xs font-medium transition-colors " +
    (active ? "bg-brand-wine text-brand-onwine" : "text-app-muted hover:text-app-text")} />
</div>

// Slider y checkbox: color nativo de marca
<input type="range" className="h-1.5 flex-1 accent-brand-wine-hi" />
<input type="checkbox" className="h-3.5 w-3.5 accent-brand-wine-hi" />

// Menú flotante
<div className="absolute left-0 top-full z-30 mt-1 w-52 rounded-md border border-app-line bg-app-panel py-1 shadow-xl">
  <div className="my-1 h-px bg-app-line" /> {/* divisor */}
</div>

// Divisor vertical en barra de herramientas
<div className="mx-1 h-9 w-px self-center bg-app-line" />
```

Paneles con scroll: añadir `scroll-thin`. Layout raíz: `flex h-screen w-screen flex-col
overflow-hidden bg-app-bg text-app-text`.

## Estados

| Estado | Tratamiento |
|---|---|
| Hover (secundario) | `hover:border-brand-wine-hi` o `hover:text-app-text` |
| Foco | `focus:border-brand-wine-hi` (borde, no anillo grueso) |
| Activo/seleccionado | `bg-brand-wine text-brand-onwine` |
| Deshabilitado | `opacity-40 pointer-events-none` |
| Error / destructivo | `text-app-danger` / `border-app-danger` (token que cambia con el tema) |
| Aviso / ok | aviso en `brand-cream-lo`; ok en `app-muted` — sin verdes ni azules saturados |

## Tema claro

`data-theme="light"` en `<html>` remapea los tokens (ver `tokens.css`): fondos papel cálido
(`#efeae0`/`#fdfcf9`), texto casi negro cálido. Los componentes **no cambian de clases**:
todo usa tokens `app-*` y `brand-*`. Nunca `bg-white`, `bg-gray-*`, `text-black`.

## Iconos

`lucide-react` (o `lucide` / `lucide-static` sin React), trazo fino, 14–16 px en
controles, color heredado (`currentColor`). Sin iconos rellenos ni de colores. No
dibujes los paths de memoria: impórtalos de la librería.

## Idioma

Interfaz en español: Contenido · Diseño · Revisión, Deshacer, Exportar, Aplicar a todas.

## Errores comunes

- Clases de color crudas de Tailwind (`bg-zinc-900`, `text-white`, `bg-red-500`) → usar tokens.
- Acentos en azul/índigo por defecto de Tailwind (`focus:ring-blue-500`) → `brand-wine-hi`.
- Tarjetas con sombra y sin borde → borde `app-line`, sin sombra.
- Títulos de sección en sentence case grandes → mayúsculas pequeñas con tracking, crema.
