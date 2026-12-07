# Spike: ¿se puede quitar y recomponer un párrafo con PDFium?

Fecha: 2026-12-06 · Plan: `docs/superpowers/plans/2026-12-06-editor-fase0-1-texto-seleccionable.md` (tarea 0) · El código del ensayo era desechable y se borró.

## Conclusión

**Sí: se sigue con el enfoque A** (edición real con PDFium), con un cambio respecto al diseño:
**no se puede reutilizar la fuente incrustada del original**; el texto nuevo tiene que ir con una
fuente completa que pongamos nosotros.

## Qué se probó

Con la PDFium incluida (pdfium-render 0.9.6): abrir, quitar de la página los objetos de texto del
primer párrafo, escribir el párrafo otra vez cambiando una palabra por otra más larga
(«EXTRAORDINARIAMENTE») y partiendo las líneas de nuevo, regenerar el contenido y guardar. Después,
sobre la copia: comparar la imagen de la página fuera de la caja del párrafo, extraer el texto y
mirar la estructura con qpdf.

`docs/examples/` está vacío en este equipo, así que los PDFs se generaron aquí: 6 con el
LibreOffice incluido (docx, odt, rtf, pptx, xlsx y un HTML con párrafos largos, cursiva, dos
columnas, tabla y texto justificado), 2 con Edge (Chromium) y los de `tests/fixtures` (PDF/A,
con contraseña de propietario). **No se probó** con PDFs de Word ni de Acrobat, ni con uno firmado
ni con uno escaneado con OCR: queda para la fase 8 con documentos reales del usuario.

## Resultados

| Pregunta | Resultado |
|---|---|
| ¿Se quita el párrafo sin tocar lo demás? | Sí. 0 píxeles distintos fuera de la caja del párrafo en los 8 PDFs con párrafos de verdad (los 2 con diferencias son títulos de una línea donde el texto nuevo, más largo, se sale de la caja medida: defecto del ensayo, comprobado a la vista) |
| ¿El texto viejo desaparece del archivo? | Sí: la palabra cambiada ya no se extrae |
| ¿El texto nuevo se extrae (copiar, buscar)? | Sí con una fuente nuestra (estándar o TrueType cargada). **No** con la fuente original |
| ¿Se puede escribir con la fuente incrustada original? | **No de forma fiable.** Son subconjuntos: las letras que no estaban se pierden **sin error** («edición» → «ΩŁ₪ЖZqñ» dejó solo «qñ»), y en los PDFs de Chromium se pierden incluso letras que sí están (usa glifos de ligadura). El texto resultante tampoco se extrae |
| ¿Se conserva el cifrado? | Sí (misma revisión y permisos según `qpdf --show-encryption`) |
| ¿Se conservan catálogo, metadatos, etiquetado, intención de salida? | Las claves del catálogo siguen todas. El texto nuevo **no** queda etiquetado (accesibilidad) |
| ¿Cómo guarda PDFium? | Reescribe el documento entero (cambian el número de objetos y el tamaño). Una firma digital deja de valer siempre |
| Granularidad de los objetos de texto | LibreOffice: 1 objeto por línea. Chromium: ~9 por línea (por palabra o trozo), con cajas ajustadas a cada glifo: la línea base hay que leerla de la matriz del objeto, no de su caja |
| Peso del archivo | Fuente estándar (Helvetica): +2 a +7 KB. Fuente TrueType completa: **+830 KB** (Calibri del sistema) o **+290 KB** (Carlito). PDFium no hace subconjunto |
| Aspecto | Con Calibri del sistema sobre un PDF en Calibri, el párrafo recompuesto no se distingue del resto. Con Helvetica se nota el cambio de letra |

## Qué cambia en el diseño de la fase 8

1. **Fuente del texto editado**, por este orden: la misma familia instalada en el sistema; si no,
   una libre de métrica compatible de las que ya vienen con el LibreOffice incluido
   (`vendor/libreoffice/Fonts`: Carlito ≈ Calibri, Caladea ≈ Cambria, Liberation ≈ Arial/Times/Courier);
   si no, una estándar. Siempre se dice cuál se usó.
2. **Hacer subconjunto** de la fuente incrustada después de guardar (el proyecto ya tiene esa
   pieza en `sp-docops/src/pdfa/fonts.rs`), para no engordar cada copia cientos de KB.
3. El párrafo entero pasa a la fuente nueva (no se mezcla con la original dentro del mismo bloque).
4. Línea base y posición de cada línea, desde la matriz de los objetos; agrupar en párrafos con
   `sp-reflow`, no con las cajas de los objetos.
5. Avisos que hay que dar: firma digital invalidada; el texto editado no queda etiquetado para
   lectores de pantalla; un PDF/A puede dejar de cumplirlo.

## Riesgos que siguen abiertos

- PDFs de Word y Acrobat (texto dentro de formularios XObject, espaciado por carácter) sin probar.
- Texto justificado: al recomponer hay que repartir el espacio entre palabras nosotros.
- Licencia de incrustación de las fuentes del sistema (bit `fsType`): hay que respetarlo y, si la
  fuente no lo permite, pasar a la libre equivalente.
