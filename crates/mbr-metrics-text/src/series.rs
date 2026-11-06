//! Shared storage for labelled series: a `BTreeMap` from declared label values to a cell.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLock};

use crate::error::{MetricsError, Result};
use crate::label::{Bounds, LabelValue, validate_label_name, validate_name};

pub(crate) type Key = Vec<&'static str>;
/// Label pairs as they appear on a sample.
pub(crate) type Labels = Vec<(&'static str, std::borrow::Cow<'static, str>)>;

/// One declared label: its name and the values it admits.
struct Label {
    name: &'static str,
    allowed: Vec<&'static str>,
}

pub(crate) struct Series<T> {
    name: &'static str,
    help: &'static str,
    labels: Vec<Label>,
    make: Box<dyn Fn() -> T + Send + Sync>,
    cells: RwLock<BTreeMap<Key, Arc<T>>>,
}

impl<T> std::fmt::Debug for Series<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Series")
            .field("name", &self.name)
            .field(
                "labels",
                &self.labels.iter().map(|l| l.name).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

impl<T: Send + Sync> Series<T> {
    /// Validates the metric and label names.
    pub(crate) fn bounded(
        name: &'static str,
        help: &'static str,
        bounds: Bounds,
        make: impl Fn() -> T + Send + Sync + 'static,
    ) -> Result<Self> {
        validate_name(name)?;
        let labels = bounds
            .iter()
            .map(|(label, allowed)| {
                validate_label_name(label)?;
                Ok(Label {
                    name: label,
                    allowed: allowed.to_vec(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            name,
            help,
            labels,
            make: Box::new(make),
            cells: RwLock::new(BTreeMap::new()),
        })
    }

    /// One series per `L::all()` variant, created now.
    pub(crate) fn typed<L: LabelValue>(
        name: &'static str,
        help: &'static str,
        make: impl Fn() -> T + Send + Sync + 'static,
    ) -> Result<Self> {
        validate_name(name)?;
        let variants: Vec<Key> = L::all().iter().map(LabelValue::values).collect();
        let labels = L::NAMES
            .iter()
            .enumerate()
            .map(|(i, label)| {
                validate_label_name(label)?;
                let mut allowed: Vec<&'static str> =
                    variants.iter().filter_map(|v| v.get(i).copied()).collect();
                allowed.sort_unstable();
                allowed.dedup();
                Ok(Label {
                    name: label,
                    allowed,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let series = Self {
            name,
            help,
            labels,
            make: Box::new(make),
            cells: RwLock::new(BTreeMap::new()),
        };
        for key in variants {
            debug_assert_eq!(key.len(), L::NAMES.len(), "LabelValue::values arity");
            series.cell(key);
        }
        Ok(series)
    }

    pub(crate) const fn name(&self) -> &'static str {
        self.name
    }

    pub(crate) const fn help(&self) -> &'static str {
        self.help
    }

    pub(crate) const fn is_unlabelled(&self) -> bool {
        self.labels.is_empty()
    }

    /// Resolve user-supplied values to the declared `'static` strings.
    pub(crate) fn resolve(&self, values: &[&str]) -> Result<Key> {
        if values.len() != self.labels.len() {
            return Err(MetricsError::LabelArity {
                metric: self.name,
                expected: self.labels.len(),
                got: values.len(),
            });
        }
        values
            .iter()
            .zip(&self.labels)
            .map(|(value, label)| {
                label
                    .allowed
                    .iter()
                    .copied()
                    .find(|declared| declared == value)
                    .ok_or_else(|| MetricsError::UnknownLabel {
                        metric: self.name,
                        label: label.name,
                        value: (*value).to_owned(),
                    })
            })
            .collect()
    }

    /// The cell for `key`, created on first use.
    pub(crate) fn cell(&self, key: Key) -> Arc<T> {
        if let Some(cell) = self
            .cells
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return Arc::clone(cell);
        }
        let mut cells = self.cells.write().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(cells.entry(key).or_insert_with(|| Arc::new((self.make)())))
    }

    /// Resolve then fetch.
    pub(crate) fn get(&self, values: &[&str]) -> Result<Arc<T>> {
        Ok(self.cell(self.resolve(values)?))
    }

    /// Visit every series in label order.
    pub(crate) fn for_each(&self, mut f: impl FnMut(Labels, &T)) {
        let cells = self.cells.read().unwrap_or_else(PoisonError::into_inner);
        for (key, cell) in cells.iter() {
            let labels: Labels = self
                .labels
                .iter()
                .zip(key)
                .map(|(label, value)| (label.name, std::borrow::Cow::Borrowed(*value)))
                .collect();
            f(labels, cell);
        }
    }
}
