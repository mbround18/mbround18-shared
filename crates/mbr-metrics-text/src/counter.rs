//! Monotonic `u64` counters.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::Result;
use crate::label::{Bounds, LabelValue};
use crate::registry::{Collector, Kind, Sample, SampleValue};
use crate::series::Series;

/// A counter family with a declared label set.
#[derive(Debug)]
pub struct Counter {
    series: Series<AtomicU64>,
}

impl Counter {
    /// A counter whose label values are listed in `bounds`.
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`](crate::MetricsError::InvalidName) for a bad metric or label
    /// name.
    pub fn bounded(name: &'static str, help: &'static str, bounds: Bounds) -> Result<Self> {
        Ok(Self {
            series: Series::bounded(name, help, bounds, AtomicU64::default)?,
        })
    }

    /// A counter with no labels.
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`](crate::MetricsError::InvalidName) for a bad metric name.
    pub fn unlabelled(name: &'static str, help: &'static str) -> Result<Self> {
        Self::bounded(name, help, &[])
    }

    pub(crate) fn typed<L: LabelValue>(name: &'static str, help: &'static str) -> Result<Self> {
        Ok(Self {
            series: Series::typed::<L>(name, help, AtomicU64::default)?,
        })
    }

    /// The series for `values` (one per declared label, in order). Lock-free afterwards.
    ///
    /// # Errors
    /// [`MetricsError::LabelArity`](crate::MetricsError::LabelArity) or
    /// [`MetricsError::UnknownLabel`](crate::MetricsError::UnknownLabel).
    pub fn with(&self, values: &[&str]) -> Result<CounterHandle> {
        self.series.get(values).map(CounterHandle)
    }

    pub(crate) fn with_key(&self, key: Vec<&'static str>) -> CounterHandle {
        CounterHandle(self.series.cell(key))
    }

    /// Increment the unlabelled series by one. Does nothing (and panics in debug builds) on a
    /// labelled counter: use [`Counter::with`].
    pub fn inc(&self) {
        self.add(1);
    }

    /// Add `n` to the unlabelled series. See [`Counter::inc`].
    pub fn add(&self, n: u64) {
        debug_assert!(
            self.series.is_unlabelled(),
            "Counter::add on labelled counter {}; use with()",
            self.series.name()
        );
        if let Ok(handle) = self.with(&[]) {
            handle.add(n);
        }
    }
}

impl Collector for Counter {
    fn name(&self) -> &'static str {
        self.series.name()
    }

    fn help(&self) -> &'static str {
        self.series.help()
    }

    fn kind(&self) -> Kind {
        Kind::Counter
    }

    fn collect(&self) -> Vec<Sample> {
        let mut out = Vec::new();
        self.series.for_each(|labels, cell| {
            out.push(Sample {
                suffix: "",
                labels,
                value: SampleValue::U64(cell.load(Ordering::Relaxed)),
            });
        });
        out
    }
}

/// One counter series. Cheap to clone; every operation is a single atomic.
#[derive(Debug, Clone)]
pub struct CounterHandle(pub(crate) Arc<AtomicU64>);

impl CounterHandle {
    /// Add one.
    pub fn inc(&self) {
        self.add(1);
    }

    /// Add `n`.
    pub fn add(&self, n: u64) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }

    /// Current value.
    #[must_use]
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// A counter whose labels are an enum implementing [`LabelValue`]; `with` cannot fail and every
/// series exists from the start.
///
/// Register it with [`Registry::register`](crate::Registry::register) wrapped in an `Arc`:
/// the type is `Clone`, so keep a copy for recording.
#[derive(Debug, Clone)]
pub struct TypedCounter<L: LabelValue> {
    inner: Arc<Counter>,
    _labels: std::marker::PhantomData<L>,
}

impl<L: LabelValue> TypedCounter<L> {
    /// Create the family with one zeroed series per `L::all()` variant.
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`](crate::MetricsError::InvalidName) for a bad metric or label
    /// name.
    pub fn new(name: &'static str, help: &'static str) -> Result<Self> {
        Ok(Self {
            inner: Arc::new(Counter::typed::<L>(name, help)?),
            _labels: std::marker::PhantomData,
        })
    }

    /// The series for `label`.
    #[must_use]
    pub fn with(&self, label: L) -> CounterHandle {
        self.inner.with_key(label.values())
    }
}

impl<L: LabelValue> Collector for TypedCounter<L> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn help(&self) -> &'static str {
        self.inner.help()
    }

    fn kind(&self) -> Kind {
        Kind::Counter
    }

    fn collect(&self) -> Vec<Sample> {
        self.inner.collect()
    }
}
