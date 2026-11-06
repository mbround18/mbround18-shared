//! Gauges: `i64` ([`Gauge`]) and `f64` ([`GaugeF64`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use crate::error::Result;
use crate::label::{Bounds, LabelValue};
use crate::registry::{Collector, Kind, Sample, SampleValue};
use crate::series::Series;

/// An integer gauge family with a declared label set.
#[derive(Debug)]
pub struct Gauge {
    series: Series<AtomicI64>,
}

impl Gauge {
    /// A gauge whose label values are listed in `bounds`.
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`](crate::MetricsError::InvalidName).
    pub fn bounded(name: &'static str, help: &'static str, bounds: Bounds) -> Result<Self> {
        Ok(Self {
            series: Series::bounded(name, help, bounds, AtomicI64::default)?,
        })
    }

    /// A gauge with no labels.
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`](crate::MetricsError::InvalidName).
    pub fn unlabelled(name: &'static str, help: &'static str) -> Result<Self> {
        Self::bounded(name, help, &[])
    }

    pub(crate) fn typed<L: LabelValue>(name: &'static str, help: &'static str) -> Result<Self> {
        Ok(Self {
            series: Series::typed::<L>(name, help, AtomicI64::default)?,
        })
    }

    /// The series for `values`.
    ///
    /// # Errors
    /// [`MetricsError::LabelArity`](crate::MetricsError::LabelArity) or
    /// [`MetricsError::UnknownLabel`](crate::MetricsError::UnknownLabel).
    pub fn with(&self, values: &[&str]) -> Result<GaugeHandle> {
        self.series.get(values).map(GaugeHandle)
    }

    pub(crate) fn with_key(&self, key: Vec<&'static str>) -> GaugeHandle {
        GaugeHandle(self.series.cell(key))
    }

    fn unlabelled_handle(&self) -> Option<GaugeHandle> {
        debug_assert!(
            self.series.is_unlabelled(),
            "Gauge op on labelled gauge {}; use with()",
            self.series.name()
        );
        self.with(&[]).ok()
    }

    /// Set the unlabelled series. No-op (debug panic) on a labelled gauge.
    pub fn set(&self, value: i64) {
        if let Some(h) = self.unlabelled_handle() {
            h.set(value);
        }
    }

    /// Add to the unlabelled series.
    pub fn add(&self, delta: i64) {
        if let Some(h) = self.unlabelled_handle() {
            h.add(delta);
        }
    }

    /// Add one to the unlabelled series.
    pub fn inc(&self) {
        self.add(1);
    }

    /// Subtract one from the unlabelled series.
    pub fn dec(&self) {
        self.add(-1);
    }
}

impl Collector for Gauge {
    fn name(&self) -> &'static str {
        self.series.name()
    }

    fn help(&self) -> &'static str {
        self.series.help()
    }

    fn kind(&self) -> Kind {
        Kind::Gauge
    }

    fn collect(&self) -> Vec<Sample> {
        let mut out = Vec::new();
        self.series.for_each(|labels, cell| {
            out.push(Sample {
                suffix: "",
                labels,
                value: SampleValue::I64(cell.load(Ordering::Relaxed)),
            });
        });
        out
    }
}

/// One integer gauge series.
#[derive(Debug, Clone)]
pub struct GaugeHandle(pub(crate) Arc<AtomicI64>);

impl GaugeHandle {
    /// Replace the value.
    pub fn set(&self, value: i64) {
        self.0.store(value, Ordering::Relaxed);
    }

    /// Add `delta` (may be negative).
    pub fn add(&self, delta: i64) {
        self.0.fetch_add(delta, Ordering::Relaxed);
    }

    /// Add one.
    pub fn inc(&self) {
        self.add(1);
    }

    /// Subtract one.
    pub fn dec(&self) {
        self.add(-1);
    }

    /// Current value.
    #[must_use]
    pub fn get(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// A floating-point gauge family (ratios, temperatures, seconds since epoch).
#[derive(Debug)]
pub struct GaugeF64 {
    series: Series<AtomicU64>,
}

impl GaugeF64 {
    /// A gauge whose label values are listed in `bounds`.
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`](crate::MetricsError::InvalidName).
    pub fn bounded(name: &'static str, help: &'static str, bounds: Bounds) -> Result<Self> {
        Ok(Self {
            series: Series::bounded(name, help, bounds, AtomicU64::default)?,
        })
    }

    /// A gauge with no labels.
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`](crate::MetricsError::InvalidName).
    pub fn unlabelled(name: &'static str, help: &'static str) -> Result<Self> {
        Self::bounded(name, help, &[])
    }

    /// The series for `values`.
    ///
    /// # Errors
    /// [`MetricsError::LabelArity`](crate::MetricsError::LabelArity) or
    /// [`MetricsError::UnknownLabel`](crate::MetricsError::UnknownLabel).
    pub fn with(&self, values: &[&str]) -> Result<GaugeF64Handle> {
        self.series.get(values).map(GaugeF64Handle)
    }

    /// Set the unlabelled series. No-op (debug panic) on a labelled gauge.
    pub fn set(&self, value: f64) {
        debug_assert!(
            self.series.is_unlabelled(),
            "GaugeF64::set on labelled gauge {}; use with()",
            self.series.name()
        );
        if let Ok(h) = self.with(&[]) {
            h.set(value);
        }
    }

    /// Current value of the unlabelled series (`0.0` if labelled).
    #[must_use]
    pub fn get(&self) -> f64 {
        self.with(&[]).map_or(0.0, |h| h.get())
    }
}

impl Collector for GaugeF64 {
    fn name(&self) -> &'static str {
        self.series.name()
    }

    fn help(&self) -> &'static str {
        self.series.help()
    }

    fn kind(&self) -> Kind {
        Kind::Gauge
    }

    fn collect(&self) -> Vec<Sample> {
        let mut out = Vec::new();
        self.series.for_each(|labels, cell| {
            out.push(Sample {
                suffix: "",
                labels,
                value: SampleValue::F64(f64::from_bits(cell.load(Ordering::Relaxed))),
            });
        });
        out
    }
}

/// One `f64` gauge series; the value is stored as its bit pattern in an `AtomicU64`.
#[derive(Debug, Clone)]
pub struct GaugeF64Handle(pub(crate) Arc<AtomicU64>);

impl GaugeF64Handle {
    /// Replace the value.
    pub fn set(&self, value: f64) {
        self.0.store(value.to_bits(), Ordering::Relaxed);
    }

    /// Current value.
    #[must_use]
    pub fn get(&self) -> f64 {
        f64::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// An integer gauge whose labels are a [`LabelValue`] enum.
#[derive(Debug, Clone)]
pub struct TypedGauge<L: LabelValue> {
    inner: Arc<Gauge>,
    _labels: std::marker::PhantomData<L>,
}

impl<L: LabelValue> TypedGauge<L> {
    /// Create the family with one zeroed series per variant.
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`](crate::MetricsError::InvalidName).
    pub fn new(name: &'static str, help: &'static str) -> Result<Self> {
        Ok(Self {
            inner: Arc::new(Gauge::typed::<L>(name, help)?),
            _labels: std::marker::PhantomData,
        })
    }

    /// The series for `label`.
    #[must_use]
    pub fn with(&self, label: L) -> GaugeHandle {
        self.inner.with_key(label.values())
    }
}

impl<L: LabelValue> Collector for TypedGauge<L> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn help(&self) -> &'static str {
        self.inner.help()
    }

    fn kind(&self) -> Kind {
        Kind::Gauge
    }

    fn collect(&self) -> Vec<Sample> {
        self.inner.collect()
    }
}
