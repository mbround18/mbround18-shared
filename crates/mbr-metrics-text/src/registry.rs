//! [`Registry`]: an ordered set of [`Collector`]s with unique names.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, PoisonError, RwLock};

use crate::counter::Counter;
use crate::error::{MetricsError, Result};
use crate::gauge::{Gauge, GaugeF64};
use crate::histogram::{Buckets, Histogram};
use crate::label::Bounds;

/// What a family exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Monotonic count.
    Counter,
    /// Point-in-time value.
    Gauge,
    /// Cumulative buckets plus `_sum` and `_count`.
    Histogram,
}

impl Kind {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Counter => "counter",
            Self::Gauge => "gauge",
            Self::Histogram => "histogram",
        }
    }
}

/// One sample value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SampleValue {
    /// Counters, `_bucket`, `_count`.
    U64(u64),
    /// Integer gauges.
    I64(i64),
    /// `GaugeF64` and `_sum`.
    F64(f64),
}

/// One line of exposition before formatting.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// `""`, `"_bucket"`, `"_sum"` or `"_count"`.
    pub suffix: &'static str,
    /// Label pairs in declaration order; `le` last for buckets.
    pub labels: Vec<(&'static str, Cow<'static, str>)>,
    /// The value.
    pub value: SampleValue,
}

/// A collector and its samples at one instant.
#[derive(Debug, Clone, PartialEq)]
pub struct Family {
    /// Metric name.
    pub name: &'static str,
    /// Help text.
    pub help: &'static str,
    /// Family kind.
    pub kind: Kind,
    /// Samples, series in label order.
    pub samples: Vec<Sample>,
}

/// Anything the registry can render. Implemented by every metric type here; implement it
/// yourself for computed metrics.
pub trait Collector: Send + Sync {
    /// Metric name (validated at construction).
    fn name(&self) -> &'static str;
    /// Help text.
    fn help(&self) -> &'static str;
    /// Family kind.
    fn kind(&self) -> Kind;
    /// Current samples.
    fn collect(&self) -> Vec<Sample>;
}

/// Metric families in registration order.
#[derive(Default)]
pub struct Registry {
    collectors: RwLock<Vec<Arc<dyn Collector>>>,
    names: RwLock<HashSet<&'static str>>,
}

impl fmt::Debug for Registry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = self.names.read().unwrap_or_else(PoisonError::into_inner);
        let collectors = self
            .collectors
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        f.debug_struct("Registry")
            .field("collectors", &collectors)
            .field("names", &*names)
            .finish()
    }
}

impl Registry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a collector.
    ///
    /// # Errors
    /// [`MetricsError::DuplicateName`] if a collector with that name is already registered.
    pub fn register<C: Collector + 'static>(&self, collector: Arc<C>) -> Result<()> {
        let name = collector.name();
        let mut names = self.names.write().unwrap_or_else(PoisonError::into_inner);
        if !names.insert(name) {
            return Err(MetricsError::DuplicateName { name });
        }
        self.collectors
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(collector);
        drop(names);
        Ok(())
    }

    /// Create and register a bounded [`Counter`].
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`] or [`MetricsError::DuplicateName`].
    pub fn counter(
        &self,
        name: &'static str,
        help: &'static str,
        bounds: Bounds,
    ) -> Result<Arc<Counter>> {
        let c = Arc::new(Counter::bounded(name, help, bounds)?);
        self.register(Arc::clone(&c))?;
        Ok(c)
    }

    /// Create and register a bounded [`Gauge`].
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`] or [`MetricsError::DuplicateName`].
    pub fn gauge(
        &self,
        name: &'static str,
        help: &'static str,
        bounds: Bounds,
    ) -> Result<Arc<Gauge>> {
        let g = Arc::new(Gauge::bounded(name, help, bounds)?);
        self.register(Arc::clone(&g))?;
        Ok(g)
    }

    /// Create and register a bounded [`GaugeF64`].
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`] or [`MetricsError::DuplicateName`].
    pub fn gauge_f64(
        &self,
        name: &'static str,
        help: &'static str,
        bounds: Bounds,
    ) -> Result<Arc<GaugeF64>> {
        let g = Arc::new(GaugeF64::bounded(name, help, bounds)?);
        self.register(Arc::clone(&g))?;
        Ok(g)
    }

    /// Create and register a bounded [`Histogram`].
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`] or [`MetricsError::DuplicateName`].
    pub fn histogram(
        &self,
        name: &'static str,
        help: &'static str,
        bounds: Bounds,
        buckets: Buckets,
    ) -> Result<Arc<Histogram>> {
        let h = Arc::new(Histogram::bounded(name, help, bounds, buckets)?);
        self.register(Arc::clone(&h))?;
        Ok(h)
    }

    /// Every family with its current samples, in registration order.
    #[must_use]
    pub fn snapshot(&self) -> Vec<Family> {
        let collectors = self
            .collectors
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        collectors
            .iter()
            .map(|c| Family {
                name: c.name(),
                help: c.help(),
                kind: c.kind(),
                samples: c.collect(),
            })
            .collect()
    }

    /// The Prometheus text exposition (version 0.0.4).
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        // Writing to a String cannot fail.
        let _ = self.render_into(&mut out);
        out
    }

    /// Write the exposition into `out`; same bytes as [`Registry::render`].
    ///
    /// # Errors
    /// Whatever `out` returns.
    pub fn render_into(&self, out: &mut impl fmt::Write) -> fmt::Result {
        crate::text::write(&self.snapshot(), out)
    }
}
