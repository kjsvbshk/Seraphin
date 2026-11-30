---
name: seraphin-piezas
description: Úsala cuando diseñes o generes piezas gráficas con estilo Seraphin — carruseles, posts, historias, portadas, láminas de dato/cifra, cierres, imágenes para Instagram, TikTok o LinkedIn, renderizadas en canvas, HTML/CSS, SVG o con IA. Keywords: carrusel, slide, lámina, post, story, 4:5, 9:16, grano, eyebrow, titular, cifra.
---

# Seraphin · Piezas gráficas

**Requiere:** seraphin-marca (colores, familias, voz).

## Principio

Una pieza Seraphin es **un cartel editorial**: fondo de color profundo con textura de grano,
un titular display pesado con una palabra en serif itálica, etiquetas mono pequeñas y mucho
margen. Una idea por lámina. Nada de stickers, emojis, sombras de texto, contornos ni
degradados arcoíris.

## Lienzos (px)

| Id | Formato | W×H | Margen lateral | Arriba | Abajo | Notas |
|---|---|---|---|---|---|---|
| IG | Instagram 4:5 (por defecto) | 1080×1350 | 90 | 90 | 90 | |
| IGQ | Instagram 1:1 | 1080×1080 | 80 | 80 | 80 | |
| IGS | Historia 9:16 | 1080×1920 | 76 | 148 | 198 | tipo ×1.3; marca baja a y≈150 |
| TT | TikTok 9:16 | 1080×1920 | 90 | 240 | 360 | reservar 180 px a la derecha; centrar el contenido en lo visible; tipo ×1.12 |
| LI | LinkedIn 4:5 | 1080×1350 | 90 | 90 | 90 | |

Escalas pensadas sobre 1080 de ancho; si cambias de resolución, escala todo proporcional.

## Anatomía de una lámina

```
┌──────────────────────────────────────┐
│ SERAPHIN                     02 · 05 │  cabecera: wordmark mono 22/700 · contador mono 18 al 72 %
│                                      │
│ SECCIÓN                              │  eyebrow: mono, MAYÚSC., tracking .2em, color acento
│ Un titular                           │  titular: display 800, tracking -.035em, interl. 1.03
│ *claro* y directo                    │  acento: serif itálica 500, misma talla, color acento
│ Una línea que amplía el titular.     │  apoyo: sans 400, interlineado 1.5
│                                      │
│ ▬ ▬ ▬ ▬ ▬                            │  pie: barra segmentada (activo en acento)
└──────────────────────────────────────┘
```

## Escala tipográfica (px a 1080 de ancho; máx → mín al ajustar)

| Bloque | Familia / peso | Tamaño | Tracking | Interlineado |
|---|---|---|---|---|
| Titular de portada | Archivo 800 | 120 → 66 | -0.035em | 1.03 |
| Titular interior | Archivo 800 | 84 → 44 | -0.035em | 1.03 |
| Acento (dentro del titular) | Playfair Display 500 itálica | = titular | 0 | 1.03 |
| Subtítulo | Inter | 40 → 26 | 0 | 1.5 |
| Cuerpo / apoyo | Inter 400 | 34 → 22 | 0 | 1.5 |
| Lista | Inter | 38 → 24 | 0 | 1.5 |
| Eyebrow | Space Mono 400, MAYÚSC. | 24 → 17 | +0.2em | 1.4 |
| Cifra | Archivo 900 | 300 → 120 | -0.04em | 0.9 |
| Cita de cierre | Archivo / serif | 60 → 34 | | |
| Metadatos (contador, fuente, «DESLIZA →») | Space Mono 400–700, MAYÚSC. | 15–18 | +0.1em | 1.4 |

Si el texto no cabe, **reduce la talla hacia el mínimo antes de recortar copy**; si aun así
no cabe, acorta el copy. Titular ideal ≤ 90 caracteres (≤ 64 en TikTok/lienzos estrechos).

## Color

Roles por lámina, derivados de una variante `{fondo, tinta, acento}`:
- titular, apoyo, cifra, texto, wordmark → **tinta**
- acento serif, eyebrow, filetes, indicador activo, URL → **acento**
- separadores/inactivos → `rgba(255,255,255,.16)` sobre oscuro, `rgba(0,0,0,.14)` sobre claro
- metadatos mono → tinta al **72 %** de opacidad; si así no llega a 4.5:1 (pasa en
  fondos claros como la inversa crema), súbela a 85–100 %
- alerta → `#e26d5c` sobre oscuro, `#c0392b` sobre claro

Paleta de casa (por defecto): **Seraphin** — `#722f38 / #efdfbb / #d8c79a` y su inversa
`#efdfbb / #722f38 / #8f3d47`. Para series temáticas se permiten estas otras (fondo / tinta / acento):

| Paleta | Variante principal | Inversa |
|---|---|---|
| Bosque | `#14382a` `#f4ead2` `#f5d65c` | `#f5d65c` `#14382a` `#14382a` |
| Marino | `#0b1f3a` `#f2e6cf` `#f0a44b` | `#f0a44b` `#0b1f3a` `#0b1f3a` |
| Terracota | `#9a3b1f` `#f7e9d6` `#f2d6b3` | `#f2d6b3` `#4a1e12` `#9a3b1f` |
| Petróleo | `#0e3b43` `#eef6f3` `#7fd1c1` | `#7fd1c1` `#0e3b43` `#0e3b43` |
| Ciruela | `#4a1e3c` `#f6e8ee` `#f2b8c6` | `#f2b8c6` `#4a1e3c` `#4a1e3c` |
| Índigo | `#2a2e7a` `#eef2fb` `#9fe3ff` | `#9fe3ff` `#2a2e7a` `#2a2e7a` |
| Grafito | `#23262b` `#f0f2ee` `#cbdab9` | `#cbdab9` `#23262b` `#23262b` |
| Mostaza | `#1f1a0a` `#f5d65c` `#d9a21b` | `#d9a21b` `#1f1a0a` `#4a1e12` |
| Turquesa | `#178080` `#f2fbfa` `#ffe27a` | `#ffe27a` `#0b3b3b` `#178080` |
| Coral | `#d4472f` `#fff4e6` `#ffe3b0` | `#1e1e2a` `#f7ece8` `#f5a08f` |
| Arena | `#e9dcc4` `#2b2418` `#9a3b1f` | `#2b2418` `#e9dcc4` `#e9dcc4` |

Una paleta por carrusel; alternar entre su variante principal e inversa está bien (p. ej.
portada principal, lámina de dato inversa). Tintas siempre cálidas/rotas, nunca `#fff`/`#000` puros.

## Fondo (la textura Seraphin)

«Oscurecer X %» = mezclar el color con negro al X % (RGB × (1 − X)); «aclarar X %» =
mezclar con blanco al X %.

Capas, en este orden:
1. **Base plana** del color de fondo.
2. **Degradado a 120°** derivado del propio fondo (tratamiento por defecto):
   oscuro → `fondo oscurecido 12 %` (0) · `fondo` (0.55) · `fondo aclarado 5 %` (1);
   claro → `aclarado 6 %` · `fondo` · `oscurecido 5 %`.
3. **Resplandor** radial elíptico del color de acento, esquina superior izquierda
   (centro 20 %/12 %, radios 90 %×60 % del lienzo), alfa 0.06 (oscuro) / 0.05 (claro).
   Variante «aurora»: resplandor de acento más fuerte (0.09) + contra-resplandor del fondo
   aclarado en la esquina opuesta.
4. Opcional: **patrón decorativo** (rayas diagonales 22–48°, arcos concéntricos desde una
   esquina inferior, lunares al tresbolillo, cuadros) en el color de tinta a **≤ 10 %** de opacidad.
5. **Grano**: ruido fractal monocromo (tile 160 px) en modo `overlay`, alfa ≈ 0.5 en oscuro /
   0.4 en claro. Siempre presente salvo que se pida plano.

Equivalente CSS:

```css
.pieza {
  background:
    radial-gradient(ellipse 90% 60% at 20% 12%, rgb(216 199 154 / .06), transparent 85%),
    linear-gradient(120deg, #642930 0%, #722f38 55%, #7a3a42 100%);
  position: relative;
}
.pieza::after { /* grano */
  content: ""; position: absolute; inset: 0; pointer-events: none;
  mix-blend-mode: overlay; opacity: .5;
  background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='160' height='160'%3E%3Cfilter id='n'%3E%3CfeTurbulence type='fractalNoise' baseFrequency='.9' numOctaves='2' stitchTiles='stitch'/%3E%3CfeColorMatrix type='saturate' values='0'/%3E%3C/filter%3E%3Crect width='100%25' height='100%25' filter='url(%23n)' opacity='.35'/%3E%3C/svg%3E");
}
```

Para generadores de imagen IA: «flat deep wine-red poster background, subtle 120° tonal
gradient, soft warm glow top-left, fine film grain, editorial, minimal, no objects».

## Cabecera y pie

Las posiciones verticales son de la **línea base** del texto.

- **Cabecera** (línea base en y ≈ 52 % del margen superior, p. ej. 47 px en IG): `SERAPHIN` mono 22/700 en tinta a la
  izquierda (o isotipo-círculo). A la derecha: contador `02 · 05` (mono 18, 72 %), fecha en
  mayúsculas, o un filete de acento de 64×3 px.
- **Pie** (línea base en y ≈ alto − 42 % del margen inferior, p. ej. 1312 px en IG).
  Un mismo modo para **todas** las láminas del carrusel, uno de:
  - *avance*: barra segmentada, segmentos de ≤ 28×4 px, radio 2, separación 10; activo en acento.
  - *puntos*: círculos r=5, separación 14; el activo es una píldora de 26 px.
  - *desliza*: `DESLIZA →` mono 18/700 en acento (no en la última lámina).
  - Historias: sin contador ni «desliza»; `@seraphin` mono 18/700 a 190 px del borde inferior.
- Línea de fuente opcional 30 px por encima del pie: `FUENTE: …` mono 15 al 72 %.
  Obligatoria en láminas con cifra o dato.

## Composición

- Texto alineado a la izquierda por defecto; centrado solo en portada de cita/cierre.
- Reparto con media (foto o gráfico): *apilado* (todo junto) · *texto-media* (44 % / 52 %) ·
  *media-texto* (52 % / 44 %, texto anclado abajo) · *lado* (52 % texto / 44 % media) ·
  *foco* (68 % media, texto como pie) · *cierre* (texto a pantalla completa). Separación = 4 % del alto útil.
- Fotos: a sangre con velo del fondo para legibilidad, en banda, media pieza o con marco
  redondeado; tratamiento natural, **duotono remapeado a la paleta** o B/N.
- Elementos de apoyo: chip/sello mono en contorno de acento (MAYÚSC., 22/700, padding 16),
  listas con viñeta de acento, cifra gigante con caption mono.

## Estructuras narrativas

| Plantilla | Láminas | Paleta sugerida |
|---|---|---|
| Gancho de 5 | portada fuerte · 3 desarrollos · cierre | Seraphin, degradado, grano .5 |
| Dato destacado | 4: cifra grande con contexto | Petróleo, plano, grano .3, layout foco |
| Comparativa | 4: números y lectura | Marino, degradado, texto-media |
| Guía paso a paso | 6 numeradas | Bosque, plano, rayas al 10 % |
| En blanco | 1 | Seraphin |

Las paletas sugeridas son orientativas: la de casa (Seraphin) vale para cualquier
estructura y es la opción por defecto si no se pide otra.

Roles de lámina: **portada** (titular grande, eyebrow, apoyo) · **interior** · **cierre**
(cita + autor, o llamada a la acción).

## Revisión antes de entregar

- [ ] Contraste ≥ 4.5:1 entre tinta y fondo (incluida la zona con foto).
- [ ] Titular dentro del límite de caracteres del lienzo más estrecho.
- [ ] Nada importante en la franja derecha de TikTok ni bajo la barra de historia.
- [ ] Copy: «» y …, sin dobles espacios, sin mayúsculas sostenidas largas, párrafos con punto final.
- [ ] Una paleta por pieza; grano presente; wordmark o isotipo visible.
