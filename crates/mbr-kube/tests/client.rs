//! In-cluster detection over injected seams.
#![cfg(feature = "client")]

use std::collections::HashMap;

use mbr_config::MemFs;
use mbr_kube::is_in_cluster_with;

const TOKEN: &str = "/var/run/secrets/kubernetes.io/serviceaccount/token";

fn host() -> HashMap<String, String> {
    HashMap::from([("KUBERNETES_SERVICE_HOST".to_owned(), "10.0.0.1".to_owned())])
}

#[test]
fn host_and_token_means_in_cluster() {
    assert!(is_in_cluster_with(&host(), &MemFs::new().with(TOKEN, "t")));
}

#[test]
fn token_without_host_is_not() {
    assert!(!is_in_cluster_with(
        &HashMap::<String, String>::new(),
        &MemFs::new().with(TOKEN, "t")
    ));
}

#[test]
fn host_without_token_is_not() {
    assert!(!is_in_cluster_with(&host(), &MemFs::new()));
}

#[test]
fn empty_host_is_not() {
    let env = HashMap::from([("KUBERNETES_SERVICE_HOST".to_owned(), String::new())]);
    assert!(!is_in_cluster_with(&env, &MemFs::new().with(TOKEN, "t")));
}
