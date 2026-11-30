use crate::{Availability, ConversionEngine, EngineId, EngineMode, Format};
use serde::Serialize;
use sp_core::{ErrorCode, SpError, SpResult};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use strum::IntoEnumIterator;

/// Un par origen → destino que algún motor registrado sabe convertir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PairCapability {
    pub from: Format,
    pub to: Format,
    /// `true` si ahora mismo hay un motor listo para el par (según `probe_pair`).
    pub available: bool,
    /// Motor que elegiría `Auto` (`snake_case`); `None` si no está disponible.
    pub engine: Option<String>,
    /// Por qué no está disponible (texto técnico, no para mostrar tal cual).
    pub reason: Option<String>,
}

/// Estado de un motor registrado (para Ajustes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EngineStatus {
    /// Id del motor (`snake_case`).
    pub id: String,
    /// `ready`, `missing`, `unlicensed` o `failed`.
    pub availability: String,
    /// Texto técnico opcional (qué falta o por qué falló), no para mostrar tal cual.
    pub detail: Option<String>,
}

/// Qué sabe hacer la aplicación: la interfaz se construye a partir de esto, no de listas fijas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    /// Formatos que algún motor sabe leer (sin sondear).
    pub sources: Vec<Format>,
    /// Formatos que algún motor sabe producir (sin sondear).
    pub targets: Vec<Format>,
    pub pairs: Vec<PairCapability>,
    /// Estado de cada motor registrado, en orden de registro.
    pub engines: Vec<EngineStatus>,
}

/// Motores registrados con el resultado de su sondeo en caché.
#[derive(Default)]
pub struct Registry {
    engines: Vec<Arc<dyn ConversionEngine>>,
    cache: Mutex<HashMap<EngineId, Availability>>,
    /// Sondeo por par (motor, origen, destino), perezoso.
    pair_cache: Mutex<HashMap<(EngineId, Format, Format), Availability>>,
    /// Serializa `refresh`: dos recargas simultáneas no pueden dejar el resultado más viejo.
    refresh_lock: Mutex<()>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, e: Arc<dyn ConversionEngine>) {
        self.engines.push(e);
    }

    /// Formatos que algún motor registrado sabe leer (a algún destino), sin sondear motores.
    pub fn source_formats(&self) -> Vec<Format> {
        Format::iter()
            .filter(|from| {
                Format::iter().any(|to| self.engines.iter().any(|e| e.supports(*from, to)))
                    || (*from == Format::Zip && self.zip_to_pdf_possible())
            })
            .collect()
    }

    /// ZIP → PDF lo resuelve el runner archivo a archivo: es posible si algún motor convierte a
    /// PDF algún formato de entrada.
    fn zip_to_pdf_possible(&self) -> bool {
        Format::iter()
            .filter(|f| !matches!(f, Format::Zip | Format::Pdf))
            .any(|f| self.engines.iter().any(|e| e.supports(f, Format::Pdf)))
    }

    /// Capacidades actuales: formatos de origen y destino más la disponibilidad de cada par
    /// (sondeo por par con caché; usa `refresh` para volver a sondear). Puede lanzar procesos de
    /// sondeo: llámalo fuera del hilo de la interfaz.
    pub fn capabilities(&self) -> Capabilities {
        let mut pairs = Vec::new();
        for from in Format::iter() {
            for to in Format::iter() {
                if !self.engines.iter().any(|e| e.supports(from, to)) {
                    continue;
                }
                let (available, engine, reason) = match self.select(from, to, EngineMode::Auto) {
                    Ok(e) => (true, Some(e.id().as_str().to_owned()), None),
                    Err(e) => (false, None, e.detail),
                };
                pairs.push(PairCapability {
                    from,
                    to,
                    available,
                    engine,
                    reason,
                });
            }
        }
        // ZIP → PDF: disponible si algún formato de entrada ya convierte a PDF.
        if self.zip_to_pdf_possible() {
            let available = pairs
                .iter()
                .any(|p| p.to == Format::Pdf && p.from != Format::Pdf && p.available);
            pairs.push(PairCapability {
                from: Format::Zip,
                to: Format::Pdf,
                available,
                engine: None,
                reason: (!available).then(|| "ningún motor disponible".to_owned()),
            });
        }
        let targets = Format::iter()
            .filter(|t| pairs.iter().any(|p| p.to == *t))
            .collect();
        Capabilities {
            sources: self.source_formats(),
            targets,
            pairs,
            engines: self.engine_statuses(),
        }
    }

    /// Estado de cada motor registrado (sondeo en caché; ver `refresh`).
    pub fn engine_statuses(&self) -> Vec<EngineStatus> {
        self.engines
            .iter()
            .filter_map(|e| {
                let (availability, detail) = match self.availability(e.id())? {
                    Availability::Ready => ("ready", None),
                    Availability::Missing(d) => ("missing", Some(d)),
                    Availability::Unlicensed => ("unlicensed", None),
                    Availability::Failed(d) => ("failed", Some(d)),
                };
                Some(EngineStatus {
                    id: e.id().as_str().to_owned(),
                    availability: availability.to_owned(),
                    detail,
                })
            })
            .collect()
    }

    /// Vuelve a sondear todos los motores y reemplaza la caché.
    pub fn refresh(&self) {
        let _serial = self
            .refresh_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let fresh: HashMap<_, _> = self.engines.iter().map(|e| (e.id(), e.probe())).collect();
        *self.cache.lock().unwrap_or_else(PoisonError::into_inner) = fresh;
        self.pair_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Disponibilidad del motor para el par, cacheada; el sondeo se hace fuera del candado.
    fn availability_for(
        &self,
        engine: &Arc<dyn ConversionEngine>,
        from: Format,
        to: Format,
    ) -> Availability {
        let key = (engine.id(), from, to);
        let cached = self
            .pair_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .cloned();
        if let Some(a) = cached {
            return a;
        }
        let probed = engine.probe_pair(from, to);
        self.pair_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, probed.clone());
        probed
    }

    /// Disponibilidad cacheada; sondea una sola vez por motor hasta `refresh()`.
    /// El sondeo se hace fuera del candado de la caché.
    pub fn availability(&self, id: EngineId) -> Option<Availability> {
        let engine = self.engines.iter().find(|e| e.id() == id)?;
        let cached = self
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .cloned();
        if let Some(a) = cached {
            return Some(a);
        }
        let probed = engine.probe();
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, probed.clone());
        Some(probed)
    }

    /// Prioridad en `Auto` (menor gana); en el resto manda el orden de registro:
    /// - Office→PDF: MsOffice > LibreOffice.
    /// - HTML→PDF: WebView > LibreOffice.
    /// - PDF→Office: Reflow (motor propio) > MsOffice (Word, solo PDF→Word) > LibreOffice. Si no
    ///   hay Reflow registrado (o no está listo), Word es el respaldo; LibreOffice ya no declara
    ///   PDF→Office (su importador usa Poppler, GPL).
    fn rank(id: EngineId, from: Format, to: Format) -> usize {
        let order: &[EngineId] = if to == Format::Pdf && from.is_office() {
            &[EngineId::MsOffice, EngineId::LibreOffice]
        } else if to == Format::Pdf && from == Format::Html {
            &[EngineId::WebView, EngineId::LibreOffice]
        } else if from == Format::Pdf && to.is_office() {
            &[EngineId::Reflow, EngineId::MsOffice, EngineId::LibreOffice]
        } else {
            &[]
        };
        order.iter().position(|o| *o == id).unwrap_or(order.len())
    }

    fn sorted_supporting(&self, from: Format, to: Format) -> Vec<Arc<dyn ConversionEngine>> {
        let mut v: Vec<_> = self
            .engines
            .iter()
            .filter(|e| e.supports(from, to))
            .cloned()
            .collect();
        v.sort_by_key(|e| Self::rank(e.id(), from, to));
        v
    }

    fn ready_candidates(&self, from: Format, to: Format) -> Vec<Arc<dyn ConversionEngine>> {
        let mut v = self.sorted_supporting(from, to);
        v.retain(|e| self.availability_for(e, from, to) == Availability::Ready);
        v
    }

    /// Elige motor para el par. En modo explícito nunca cambia de motor en silencio.
    pub fn select(
        &self,
        from: Format,
        to: Format,
        mode: EngineMode,
    ) -> SpResult<Arc<dyn ConversionEngine>> {
        if !self.engines.iter().any(|e| e.supports(from, to)) {
            return Err(SpError::with_detail(
                ErrorCode::Unsupported,
                format!("{} -> {}", from.extension(), to.extension()),
            ));
        }
        // El modo solo filtra si algún motor registrado con ese id soporta el par;
        // si no (p. ej. PDF -> PNG con MsOffice), se comporta como Auto.
        let wanted = match mode {
            EngineMode::Auto => None,
            EngineMode::LibreOffice => Some(EngineId::LibreOffice),
            EngineMode::MsOffice => Some(EngineId::MsOffice),
        }
        .filter(|w| {
            self.engines
                .iter()
                .any(|e| e.id() == *w && e.supports(from, to))
        });
        let mut reasons = Vec::new();
        for e in self.sorted_supporting(from, to) {
            if wanted.is_some_and(|w| e.id() != w) {
                continue;
            }
            match self.availability_for(&e, from, to) {
                Availability::Ready => return Ok(e),
                other => reasons.push(format!("{}: {}", e.id().as_str(), describe(&other))),
            }
        }
        Err(SpError::with_detail(
            ErrorCode::EngineUnavailable,
            reasons.join("; "),
        ))
    }

    /// Siguiente motor listo para el par, distinto del que falló.
    pub fn fallback(
        &self,
        from: Format,
        to: Format,
        failed: EngineId,
    ) -> Option<Arc<dyn ConversionEngine>> {
        self.ready_candidates(from, to)
            .into_iter()
            .find(|e| e.id() != failed)
    }
}

fn describe(a: &Availability) -> String {
    match a {
        Availability::Ready => "listo".into(),
        Availability::Missing(m) => format!("no instalado ({m})"),
        Availability::Unlicensed => {
            "sin licencia activa; cambia el motor a LibreOffice en Ajustes".into()
        }
        Availability::Failed(m) => format!("falló el sondeo ({m})"),
    }
}
