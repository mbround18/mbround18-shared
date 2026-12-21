//! One download per blob: across tasks, across processes, and alongside other tools; and no
//! removal while another process holds an entry.
#![cfg(feature = "download")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use common::hub::FakeHub;
use common::{Fixture, REV, content, hf};
use mbr_models::{Fetch, Manifest, Store};

const CHILD: &str = "MBR_MODELS_CHILD";

/// Runs in a child process when `MBR_MODELS_CHILD` is set; a no-op otherwise.
#[tokio::test]
async fn child() {
    let Ok(mode) = std::env::var(CHILD) else {
        return;
    };
    let var = |k: &str| std::env::var(k).unwrap();
    let m = Manifest::from_toml(&std::fs::read_to_string(var("CHILD_MANIFEST")).unwrap()).unwrap();
    let store = Store::builder()
        .hub(var("CHILD_HUB"))
        .records(var("CHILD_RECORDS"))
        .endpoint(var("CHILD_ENDPOINT"))
        .no_token()
        .finish()
        .unwrap();
    match mode.as_str() {
        "ensure" => {
            store.ensure(&m, &Fetch::default()).await.unwrap();
        }
        "hold" => {
            let held = store.open(&m).await.unwrap();
            println!("held");
            std::io::stdout().flush().unwrap();
            let mut rest = String::new();
            let _ = std::io::stdin().read_line(&mut rest);
            drop(held);
        }
        other => panic!("unknown mode {other}"),
    }
}

fn spawn_child(mode: &str, fx: &Fixture, hub: &FakeHub, m: &Manifest) -> std::process::Child {
    let manifest = fx.dir.path().join(format!("{}.toml", m.name));
    std::fs::write(&manifest, m.to_toml().unwrap()).unwrap();
    Command::new(std::env::current_exe().unwrap())
        .args(["child", "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, mode)
        .env("CHILD_MANIFEST", manifest)
        .env("CHILD_HUB", &fx.hub)
        .env("CHILD_RECORDS", &fx.records)
        .env("CHILD_ENDPOINT", hub.endpoint())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

fn store(fx: &Fixture, hub: &FakeHub) -> Store {
    fx.builder()
        .endpoint(hub.endpoint())
        .no_token()
        .finish()
        .unwrap()
}

#[tokio::test]
async fn two_tasks_download_once() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let body = content(1 << 20, 1);
    hub.serve("org/x", REV, "w.bin", &body, true).await;
    let m = hf("x", "org/x", &[("w.bin", &body)]);
    let store = store(&fx, &hub);
    let fetch = Fetch::default();
    let (a, b) = tokio::join!(store.ensure(&m, &fetch), store.ensure(&m, &fetch));
    a.unwrap();
    b.unwrap();
    assert_eq!(hub.cdn_requests(&body).await.len(), 1);
}

#[tokio::test]
async fn two_processes_download_once() {
    if std::env::var(CHILD).is_ok() {
        return;
    }
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let body = content(2 << 20, 2);
    hub.serve("org/x", REV, "w.bin", &body, true).await;
    let m = hf("x", "org/x", &[("w.bin", &body)]);
    let mut child = spawn_child("ensure", &fx, &hub, &m);
    store(&fx, &hub)
        .ensure(&m, &Fetch::default())
        .await
        .unwrap();
    let status = tokio::task::spawn_blocking(move || child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success());
    assert_eq!(hub.cdn_requests(&body).await.len(), 1);
}

#[tokio::test]
async fn waits_for_another_tools_lock() {
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let body = content(4096, 3);
    hub.serve("org/x", REV, "w.bin", &body, true).await;
    let m = hf("x", "org/x", &[("w.bin", &body)]);
    let store = store(&fx, &hub);

    // Another tool holds the blob's lock, as `hf download` does.
    let lock_path = fx
        .hub
        .join(".locks/models--org--x")
        .join(format!("{}.lock", common::sha(&body)));
    std::fs::create_dir_all(lock_path.parent().unwrap()).unwrap();
    let held = std::fs::File::create(&lock_path).unwrap();
    held.lock().unwrap();

    let task = {
        let (store, m) = (store.clone(), m.clone());
        tokio::spawn(async move { store.ensure(&m, &Fetch::default()).await.map(drop) })
    };
    // It finishes the blob (written aside, then renamed, as it does) and lets go.
    let blob = store.blob_path(&m, &m.files[0]);
    std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
    let aside = blob.with_extension("tmp");
    std::fs::write(&aside, &body).unwrap();
    std::fs::rename(&aside, &blob).unwrap();
    drop(held);

    task.await.unwrap().unwrap();
    assert!(
        hub.cdn_requests(&body).await.is_empty(),
        "nothing downloaded twice"
    );
}

#[tokio::test]
async fn remove_is_refused_while_another_process_holds_it() {
    if std::env::var(CHILD).is_ok() {
        return;
    }
    let fx = Fixture::new();
    let hub = FakeHub::start().await;
    let body = content(100, 4);
    hub.serve("org/x", REV, "w.bin", &body, true).await;
    let m = hf("x", "org/x", &[("w.bin", &body)]);
    let store = store(&fx, &hub);
    store.ensure(&m, &Fetch::default()).await.unwrap();

    let mut child = spawn_child("hold", &fx, &hub, &m);
    let mut out = BufReader::new(child.stdout.take().unwrap());
    // libtest prints "test child ... " without a newline, so "held" ends a line.
    let mut line = String::new();
    while out.read_line(&mut line).unwrap() > 0 && !line.trim_end().ends_with("held") {
        line.clear();
    }
    assert!(
        line.trim_end().ends_with("held"),
        "the child never held the entry"
    );
    assert_eq!(store.remove(&m).unwrap_err().code(), "in_use");
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    store.remove(&m).unwrap();
}
