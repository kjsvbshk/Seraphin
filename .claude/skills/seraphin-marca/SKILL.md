---
name: seraphin-marca
description: Úsala cuando trabajes en cualquier cosa con la marca Seraphin — colores, logo/isotipo, favicon, tipografías, tono de voz o copy, nombres de producto — o cuando haya que decidir si algo "se siente Seraphin". Es la base de seraphin-interfaz y seraphin-piezas. Keywords: brand, identidad visual, vino, crema, #722f38, #efdfbb, seraphim, ojo alado.
---

# Seraphin · Marca

## Esencia

Seraphin es un **serafín**: un ojo alado, celestial pero sobrio. La marca es **editorial,
cálida y contenida** — dos colores (vino + crema), mucho aire, tipografía con carácter y
una textura de grano que la aleja de lo digital-plano. Nunca chillona, nunca corporativa
genérica. El vino es el acento; no lo grita todo.

## Color de marca

| Token | Hex | Uso |
|---|---|---|
| `wine` | `#722f38` | Color principal. Fondo de isotipo, acento, estado activo |
| `wine-hi` | `#8f3d47` | Hover, foco, borde activo, `accent-color` de inputs |
| `wine-lo` | `#5a252c` | Pulsado, sombras, degradados hacia oscuro |
| `cream` | `#efdfbb` | Tinta sobre vino, titulares de marca sobre oscuro |
| `cream-lo` | `#d8c79a` | Acento secundario, títulos de sección, eyebrows |
| `onwine` | `#efdfbb` | Texto sobre vino — **siempre** crema, en cualquier tema |

Reglas:
- La pareja canónica es **vino + crema**, en los dos sentidos (fondo vino/tinta crema, o
  fondo crema/tinta vino con acento `wine-hi`).
- Texto sobre vino = crema. Nunca blanco puro, nunca negro.
- En tema claro, los tonos "crema" de texto se oscurecen a marrón (`#423416` / `#5e4c24`)
  para leerse sobre superficies claras; `onwine` no cambia.
- Sin azules, morados ni verdes de marca. Otros colores solo existen como paletas de
  contenido (ver seraphin-piezas), nunca en el chrome de marca.
- Contraste mínimo WCAG AA (4.5:1 en texto normal).

Tokens listos para copiar: [tokens.css](tokens.css) (Tailwind v4 `@theme` + tema claro).

## Logo e isotipo

Los assets viven en `seraphin-favicon/` en la raíz del proyecto. **No redibujarlos ni
recolorearlos.**

- **Isotipo**: ojo con dos alas de tres plumas, estrella de cuatro puntas arriba y abajo;
  crema `#efdfbb` sobre cuadrado vino `#722f38` con esquinas redondeadas (`rx=7` en 32).
  Fuente de verdad: `seraphin-favicon/favicon.svg`.
- **Wordmark**: `SERAPHIN` en mayúsculas, monoespaciada (Space Mono 700), tracking
  amplio (~0.1em). En UI de app también vale "Seraphin" en Inter bold `tracking-tight`
  color crema, junto al isotipo de 24 px con radio 5 px.
- **Isotipo mínimo** dentro de piezas: un círculo sólido del color de tinta.
- Handle social: `@seraphin`.

Instalación en una web nueva (copiar los archivos de `seraphin-favicon/` a `public/`):

```html
<link rel="icon" type="image/svg+xml" href="/favicon.svg">
<link rel="icon" type="image/x-icon" href="/favicon.ico">
<link rel="apple-touch-icon" sizes="180x180" href="/apple-touch-icon.png">
<link rel="manifest" href="/site.webmanifest">
<meta name="theme-color" content="#722f38">
```

## Tipografía

Cuatro roles, siempre con estas familias (Google Fonts):

| Rol | Familia | Carácter |
|---|---|---|
| display | **Archivo** 800–900 | Titulares y cifras: compacto, tracking negativo (-0.035em) |
| serif | **Playfair Display** 500 *itálica* | Acento: una o dos palabras dentro del titular |
| sans | **Inter** 400–700 | Texto corrido, UI |
| mono | **Space Mono** 400/700 | Eyebrows, etiquetas, metadatos, wordmark — MAYÚSCULAS, tracking +0.1 a +0.2em |

Alternativas aceptadas por rol si hace falta variedad: display Anton/Oswald/Bebas Neue;
serif Lora/Fraunces; sans Manrope/Work Sans; mono JetBrains Mono/IBM Plex Mono.

La firma tipográfica de Seraphin es el **contraste display pesado + serif itálica**
("Un titular *claro* y directo") y las **etiquetas mono en mayúsculas espaciadas**.

## Voz y copy

- Idioma por defecto: **español**, tuteo, frases cortas y claras. Nada de jerga de
  marketing inflada.
- Nombres de producto y UI en español (Lámina, Diseño, Revisión, Desliza →).
- Tipografía correcta: comillas latinas «» (o “” anidadas), nunca rectas `"`; elipsis `…`,
  nunca `...`; sin espacio antes de signos; sin dobles espacios.
- Párrafos terminan en signo de puntuación. Titulares no.
- Mayúsculas sostenidas solo en etiquetas mono cortas, nunca en párrafos.
- Toda cifra o dato lleva fuente real y verificable (`FUENTE: …`). Si no puedes
  verificarla, márcala como pendiente de confirmar; nunca inventes estadísticas.
- Microcopy con calidez breve: «La de casa. Vino con crema.», «Una sola lámina; tú decides.»

## Errores comunes

| Error | Correcto |
|---|---|
| Texto blanco `#fff` sobre vino | Crema `#efdfbb` |
| Vino como fondo de toda la app | Chrome oscuro neutro; vino solo como acento (ver seraphin-interfaz) |
| Inventar un logo nuevo en SVG | Usar `seraphin-favicon/favicon.svg` |
| Titular todo en serif | Display Archivo + una palabra en serif itálica |
| Etiquetas en minúscula sin tracking | Mono, MAYÚSCULAS, tracking amplio |
| `"comillas"` y `...` | «comillas» y … |
