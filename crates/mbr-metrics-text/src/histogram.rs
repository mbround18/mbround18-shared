//! Cumulative histograms with fixed bucket bounds.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::error::{MetricsError, Result};
use crate::label::{Bounds, LabelValue};
use crate::registry::{Collector, Kind, Sample, SampleValue};
use crate::series::Series;

/// Upper bounds of a histogram's buckets (`+Inf` is implicit).
#[derive(Debug, Clone, PartialEq)]
pub struct Buckets(Vec<f64>);

impl Buckets {
    /// Latency buckets in seconds: 5ms to 10s.
    #[must_use]
    pub fn latency() -> Self {
        Self(vec![
            0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
        ])
    }

    /// Explicit bounds.
    ///
    /// # Errors
    /// [`MetricsError::InvalidBuckets`] unless non-empty, finite and strictly increasing.
    pub fn new(bounds: &[f64]) -> Result<Self> {
        let valid = !bounds.is_empty()
            && bounds.iter().all(|b| b.is_finite())
            && bounds.windows(2).all(|w| w[0] < w[1]);
        if valid {
            Ok(Self(bounds.to_vec()))
        } else {
            Err(MetricsError::InvalidBuckets)
        }
    }

    /// `count` buckets of `width` starting at `start`.
    ///
    /// # Errors
    /// [`MetricsError::InvalidBuckets`] if `count` is zero or `width` is not positive and finite.
    #[allow(clippy::cast_precision_loss)]
    pub fn linear(start: f64, width: f64, count: usize) -> Result<Self> {
        let bounds: Vec<f64> = (0..count).map(|i| width.mul_add(i as f64, start)).collect();
        Self::new(&bounds)
    }

    /// `count` buckets starting at `start`, each `factor` times the previous.
    ///
    /// # Errors
    /// [`MetricsError::InvalidBuckets`] if `count` is zero, `start` is not positive or
    /// `factor` is not greater than one.
    pub fn exponential(start: f64, factor: f64, count: usize) -> Result<Self> {
        if start <= 0.0 || factor <= 1.0 {
            return Err(MetricsError::InvalidBuckets);
        }
        let mut bounds = Vec::with_capacity(count);
        let mut bound = start;
        for _ in 0..count {
            bounds.push(bound);
            bound *= factor;
        }
        Self::new(&bounds)
    }

    /// The bounds, ascending.
    #[must_use]
    pub fn bounds(&self) -> &[f64] {
        &self.0
    }
}

/// One histogram series: cumulative bucket counts, sum and count.
#[derive(Debug)]
pub struct HistogramCell {
    counts: Vec<AtomicU64>,
    sum_bits: AtomicU64,
    count: AtomicU64,
}

impl HistogramCell {
    fn new(buckets: usize) -> Self {
        Self {
            counts: (0..buckets).map(|_| AtomicU64::new(0)).collect(),
            sum_bits: AtomicU64::new(0),
            count: AtomicU64::new(0),
        }
    }

    fn observe(&self, bounds: &[f64], value: f64) {
        // Cumulative: every bucket whose bound is >= value.
        for (bound, slot) in bounds.iter().zip(&self.counts) {
            if value <= *bound {
                slot.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.count.fetch_add(1, Ordering::Relaxed);
        let _ = self
            .sum_bits
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |bits| {
                Some((f64::from_bits(bits) + value).to_bits())
            });
    }

    /// Per-bucket cumulative counts.
    #[must_use]
    pub fn counts(&self) -> Vec<u64> {
        self.counts
            .iter()
            .map(|c| c.load(Ordering::Relaxed))
            .collect()
    }

    /// Sum of observations.
    #[must_use]
    pub fn sum(&self) -> f64 {
        f64::from_bits(self.sum_bits.load(Ordering::Relaxed))
    }

    /// Number of observations.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.count.load(Ordering::Relaxed)
    }
}

/// A histogram family with a declared label set.
#[derive(Debug)]
pub struct Histogram {
    buckets: Arc<Buckets>,
    series: Series<HistogramCell>,
}

impl Histogram {
    /// A histogram whose label values are listed in `bounds`.
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`].
    pub fn bounded(
        name: &'static str,
        help: &'static str,
        bounds: Bounds,
        buckets: Buckets,
    ) -> Result<Self> {
        let len = buckets.0.len();
        Ok(Self {
            buckets: Arc::new(buckets),
            series: Series::bounded(name, help, bounds, move || HistogramCell::new(len))?,
        })
    }

    /// A histogram with no labels.
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`].
    pub fn unlabelled(name: &'static str, help: &'static str, buckets: Buckets) -> Result<Self> {
        Self::bounded(name, help, &[], buckets)
    }

    pub(crate) fn typed<L: LabelValue>(
        name: &'static str,
        help: &'static str,
        buckets: Buckets,
    ) -> Result<Self> {
        let len = buckets.0.len();
        Ok(Self {
            buckets: Arc::new(buckets),
            series: Series::typed::<L>(name, help, move || HistogramCell::new(len))?,
        })
    }

    /// The series for `values`.
    ///
    /// # Errors
    /// [`MetricsError::LabelArity`] or [`MetricsError::UnknownLabel`].
    pub fn with(&self, values: &[&str]) -> Result<HistogramHandle> {
        let key = self.series.resolve(values)?;
        Ok(self.with_key(key))
    }

    pub(crate) fn with_key(&self, key: Vec<&'static str>) -> HistogramHandle {
        HistogramHandle {
            cell: self.series.cell(key),
            buckets: Arc::clone(&self.buckets),
        }
    }

    /// Record `value` on the unlabelled series. No-op (debug panic) on a labelled histogram.
    pub fn observe(&self, value: f64) {
        debug_assert!(
            self.series.is_unlabelled(),
            "Histogram::observe on labelled histogram {}; use with()",
            self.series.name()
        );
        if let Ok(h) = self.with(&[]) {
            h.observe(value);
        }
    }

    /// The bucket bounds.
    #[must_use]
    pub fn buckets(&self) -> &Buckets {
        &self.buckets
    }
}

impl Collector for Histogram {
    fn name(&self) -> &'static str {
        self.series.name()
    }

    fn help(&self) -> &'static str {
        self.series.help()
    }

    fn kind(&self) -> Kind {
        Kind::Histogram
    }

    fn collect(&self) -> Vec<Sample> {
        let mut out = Vec::new();
        let bounds = self.buckets.bounds();
        self.series.for_each(|labels, cell| {
            let counts = cell.counts();
            let count = cell.count();
            for (bound, n) in bounds.iter().zip(counts) {
                let mut le = labels.clone();
                le.push(("le", Cow::Owned(bound.to_string())));
                out.push(Sample {
                    suffix: "_bucket",
                    labels: le,
                    value: SampleValue::U64(n),
                });
            }
            let mut le = labels.clone();
            le.push(("le", Cow::Borrowed("+Inf")));
            out.push(Sample {
                suffix: "_bucket",
                labels: le,
                value: SampleValue::U64(count),
            });
            out.push(Sample {
                suffix: "_sum",
                labels: labels.clone(),
                value: SampleValue::F64(cell.sum()),
            });
            out.push(Sample {
                suffix: "_count",
                labels,
                value: SampleValue::U64(count),
            });
        });
        out
    }
}

/// One histogram series.
#[derive(Debug, Clone)]
pub struct HistogramHandle {
    cell: Arc<HistogramCell>,
    buckets: Arc<Buckets>,
}

impl HistogramHandle {
    /// Record one observation.
    pub fn observe(&self, value: f64) {
        self.cell.observe(self.buckets.bounds(), value);
    }

    /// Record a duration in seconds.
    pub fn observe_duration(&self, duration: Duration) {
        self.observe(duration.as_secs_f64());
    }

    /// The underlying cell, for tests and bridges.
    #[must_use]
    pub fn cell(&self) -> &HistogramCell {
        &self.cell
    }
}

/// A histogram whose labels are a [`LabelValue`] enum.
#[derive(Debug, Clone)]
pub struct TypedHistogram<L: LabelValue> {
    inner: Arc<Histogram>,
    _labels: std::marker::PhantomData<L>,
}

impl<L: LabelValue> TypedHistogram<L> {
    /// Create the family with one empty series per variant.
    ///
    /// # Errors
    /// [`MetricsError::InvalidName`].
    pub fn new(name: &'static str, help: &'static str, buckets: Buckets) -> Result<Self> {
        Ok(Self {
            inner: Arc::new(Histogram::typed::<L>(name, help, buckets)?),
            _labels: std::marker::PhantomData,
        })
    }

    /// The series for `label`.
    #[must_use]
    pub fn with(&self, label: L) -> HistogramHandle {
        self.inner.with_key(label.values())
    }
}

impl<L: LabelValue> Collector for TypedHistogram<L> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn help(&self) -> &'static str {
        self.inner.help()
    }

    fn kind(&self) -> Kind {
        Kind::Histogram
    }

    fn collect(&self) -> Vec<Sample> {
        self.inner.collect()
    }
}
