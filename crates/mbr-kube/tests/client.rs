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

mod builder {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use mbr_kube::{Error, KubeClient, LazyClient};

    fn fixture() -> HashMap<String, String> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/kubeconfig.yaml"
        );
        HashMap::from([("KUBECONFIG".to_owned(), path.to_owned())])
    }

    #[tokio::test]
    async fn lookup_without_context_uses_current_context() {
        let c = KubeClient::builder()
            .lookup(fixture())
            .finish()
            .await
            .unwrap();
        assert_eq!(c.default_namespace(), "dev-ns");
    }

    #[tokio::test]
    async fn context_selects_its_namespace() {
        let c = KubeClient::builder()
            .context("prod")
            .lookup(fixture())
            .finish()
            .await
            .unwrap();
        assert_eq!(c.default_namespace(), "prod-ns");
    }

    #[tokio::test]
    async fn namespace_overrides_the_context() {
        let c = KubeClient::builder()
            .context("prod")
            .namespace("team-a")
            .lookup(fixture())
            .finish()
            .await
            .unwrap();
        assert_eq!(c.default_namespace(), "team-a");
    }

    #[tokio::test]
    async fn unknown_context_is_a_kube_error() {
        let err = KubeClient::builder()
            .context("nope")
            .lookup(fixture())
            .finish()
            .await
            .err()
            .expect("finish should fail");
        assert!(matches!(err, Error::Kube(_)), "{err:?}");
    }

    #[tokio::test]
    async fn lookup_without_kubeconfig_or_home_fails() {
        let err = KubeClient::builder()
            .lookup(HashMap::<String, String>::new())
            .finish()
            .await
            .err()
            .expect("finish should fail");
        assert!(matches!(err, Error::Kube(_)), "{err:?}");
    }

    fn counted(calls: &Arc<AtomicUsize>, fail_first: bool) -> LazyClient {
        let calls = Arc::clone(calls);
        LazyClient::with_init(move || {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            async move {
                if fail_first && n == 0 {
                    return Err(Error::MissingEnv("KUBECONFIG"));
                }
                KubeClient::builder().lookup(fixture()).finish().await
            }
        })
    }

    #[tokio::test]
    async fn lazy_client_initialises_once() {
        let calls = Arc::new(AtomicUsize::new(0));
        let lazy = counted(&calls, false);
        assert!(!lazy.is_initialized());
        let a = lazy.get().await.unwrap().default_namespace().to_owned();
        let b = lazy.get().await.unwrap().default_namespace().to_owned();
        assert_eq!((a.as_str(), b.as_str()), ("dev-ns", "dev-ns"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(lazy.is_initialized());
    }

    #[tokio::test]
    async fn lazy_client_retries_after_a_failed_init() {
        let calls = Arc::new(AtomicUsize::new(0));
        let lazy = counted(&calls, true);
        assert!(matches!(
            lazy.get().await,
            Err(Error::MissingEnv("KUBECONFIG"))
        ));
        assert!(lazy.get().await.is_ok());
        assert!(lazy.get().await.is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn lazy_client_is_const_and_default() {
        static LAZY: LazyClient = LazyClient::new();
        assert!(!LAZY.is_initialized());
        assert!(!LazyClient::default().is_initialized());
    }
}
