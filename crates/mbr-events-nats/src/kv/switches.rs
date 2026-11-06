//! [`Switches`]: runtime feature toggles read from a KV bucket, with a live watch.

use std::collections::BTreeMap;

use bytes::Bytes;
use futures::StreamExt as _;
use mbr_events_core::Result;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{debug, warn};

use super::{Entry, Kv};

/// Snapshot of every switch. Cheap to clone; clones share the same live snapshot.
#[derive(Clone, Debug)]
pub struct Switches {
    snapshot: watch::Receiver<BTreeMap<String, bool>>,
}

impl Switches {
    /// Read every key once. Nothing updates afterwards; see [`Self::watch`].
    ///
    /// # Errors
    /// Transport failures from the store.
    pub async fn load<K: Kv>(kv: &K) -> Result<Self> {
        let map = snapshot(&kv.entries().await?);
        let (_tx, rx) = watch::channel(map);
        Ok(Self { snapshot: rx })
    }

    /// Read every key, then follow changes until the returned task is aborted or the stream
    /// ends.
    ///
    /// The watch is opened before the initial read so no change between the two is missed.
    /// Deleted keys fall back to `false`.
    ///
    /// # Errors
    /// Transport failures from the store.
    pub async fn watch<K: Kv>(kv: &K) -> Result<(Self, JoinHandle<()>)> {
        let mut changes = kv.watch_all().await?;
        let (tx, rx) = watch::channel(snapshot(&kv.entries().await?));
        let task = tokio::spawn(async move {
            while let Some(item) = changes.next().await {
                match item {
                    Ok(entry) => tx.send_modify(|map| apply(map, &entry)),
                    Err(e) => {
                        warn!(error = %e, "switches: watch ended with an error");
                        break;
                    }
                }
            }
            debug!("switches: watch finished");
        });
        Ok((Self { snapshot: rx }, task))
    }

    /// `true` only when the key exists and parses as on. Unknown keys are off.
    #[must_use]
    pub fn is_enabled(&self, name: &str) -> bool {
        self.snapshot.borrow().get(name).copied().unwrap_or(false)
    }

    /// A copy of every switch.
    #[must_use]
    pub fn snapshot(&self) -> BTreeMap<String, bool> {
        self.snapshot.borrow().clone()
    }

    /// A receiver that resolves `changed()` after every applied update (tests, reloaders).
    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<BTreeMap<String, bool>> {
        self.snapshot.clone()
    }

    /// Write a switch as `"true"`/`"false"` (admin tooling and tests).
    ///
    /// # Errors
    /// Transport failures from the store.
    pub async fn set<K: Kv>(kv: &K, name: &str, enabled: bool) -> Result<u64> {
        let value = if enabled { "true" } else { "false" };
        kv.put(name, Bytes::from_static(value.as_bytes())).await
    }

    /// Parse a stored value: `true`/`false`, `1`/`0`, `on`/`off`, `yes`/`no` (any case,
    /// surrounding whitespace ignored). `None` for anything else.
    #[must_use]
    pub fn parse(value: &[u8]) -> Option<bool> {
        let text = std::str::from_utf8(value).ok()?.trim();
        if text.eq_ignore_ascii_case("true")
            || text == "1"
            || text.eq_ignore_ascii_case("on")
            || text.eq_ignore_ascii_case("yes")
        {
            Some(true)
        } else if text.eq_ignore_ascii_case("false")
            || text == "0"
            || text.eq_ignore_ascii_case("off")
            || text.eq_ignore_ascii_case("no")
        {
            Some(false)
        } else {
            None
        }
    }
}

fn snapshot(entries: &[Entry]) -> BTreeMap<String, bool> {
    let mut map = BTreeMap::new();
    for entry in entries {
        apply(&mut map, entry);
    }
    map
}

fn apply(map: &mut BTreeMap<String, bool>, entry: &Entry) {
    if entry.deleted {
        map.remove(&entry.key);
        return;
    }
    let on = Switches::parse(&entry.value).unwrap_or_else(|| {
        warn!(switch = %entry.key, "switches: unparsable value treated as off");
        false
    });
    map.insert(entry.key.clone(), on);
}

#[cfg(all(test, feature = "mem"))]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::kv::MemoryKv;

    #[test]
    fn parse_accepts_the_documented_spellings() {
        for on in ["true", "TRUE", " 1 ", "on", "Yes"] {
            assert_eq!(Switches::parse(on.as_bytes()), Some(true), "{on:?}");
        }
        for off in ["false", "0", "OFF", "no"] {
            assert_eq!(Switches::parse(off.as_bytes()), Some(false), "{off:?}");
        }
        assert_eq!(Switches::parse(b"maybe"), None);
        assert_eq!(Switches::parse(&[0xff]), None);
    }

    #[tokio::test]
    async fn load_reads_once() {
        let kv = MemoryKv::new();
        Switches::set(&kv, "beta", true).await.unwrap();
        kv.put("odd", Bytes::from_static(b"maybe")).await.unwrap();
        let switches = Switches::load(&kv).await.unwrap();
        assert!(switches.is_enabled("beta"));
        assert!(!switches.is_enabled("odd"), "unparsable is off");
        assert!(!switches.is_enabled("missing"));
        Switches::set(&kv, "beta", false).await.unwrap();
        assert!(switches.is_enabled("beta"), "load does not follow changes");
    }

    #[tokio::test]
    async fn watch_follows_set_and_delete() {
        let kv = MemoryKv::new();
        Switches::set(&kv, "beta", false).await.unwrap();
        let (switches, task) = Switches::watch(&kv).await.unwrap();
        assert!(!switches.is_enabled("beta"));
        let mut rx = switches.subscribe();

        let rev = Switches::set(&kv, "beta", true).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !switches.is_enabled("beta") {
                rx.changed().await.unwrap();
            }
        })
        .await
        .expect("watch observed the change");
        assert_eq!(switches.snapshot().len(), 1);

        assert!(kv.delete("beta", rev).await.unwrap());
        tokio::time::timeout(Duration::from_secs(5), async {
            while switches.snapshot().contains_key("beta") {
                rx.changed().await.unwrap();
            }
        })
        .await
        .expect("watch observed the delete");
        assert!(!switches.is_enabled("beta"));
        task.abort();
    }
}
