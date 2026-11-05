# Quickstart: Kubernetes Integration

```bash
cargo add mbr-kube --features controller   # default "client" + watch/controller/finalizer
```

```rust
let client = mbr_kube::client().await?;                                   // in-cluster or kubeconfig
let pod = mbr_kube::PodEnv::from_env()?;                                  // POD_NAME / POD_NAMESPACE / NODE_NAME
let readiness = mbr_health::Readiness::new();
let w = mbr_kube::watch::reflect_into(Api::<Pod>::all(client.clone()), Default::default(), readiness.register("pods"));
let ctrl = Controller::new(Api::<MyCr>::all(client.clone()), Default::default());
mbr_kube::controller::run_controller(ctrl, reconcile, default_error_policy(Duration::from_secs(60)), ctx).await?;
```

```bash
# Deploy: copy the template into fluxified, replace placeholders, encrypt, commit
cp -r templates/k8s ../fluxified/overlays/applications/myapp && cd ../fluxified/overlays/applications/myapp
sed -i 's/__APP__/myapp/g; s/__NAMESPACE__/myapp/g; s#__IMAGE__#mbround18/myapp#g; s/__IMAGE_TAG__/sha-abc1234/g; s/__HOST__/myapp.boop.ninja/g' *.yaml
cp secrets/__APP__.sops.env.example secrets/myapp.sops.env && sops --encrypt --in-place secrets/myapp.sops.env
# Probe for distroless images (no curl needed)
cargo build -p mbr-probe --profile probe --target x86_64-unknown-linux-musl
PORT=8080 ./target/x86_64-unknown-linux-musl/probe/mbr-probe ready && echo ready
make k8s-check && cargo test -p mbr-kube --all-features && make test-integration   # manifests, offline, kind
```
