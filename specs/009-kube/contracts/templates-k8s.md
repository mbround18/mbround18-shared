# Contract: `templates/k8s/`

A copyable kustomize overlay for `fluxified/overlays/applications/<app>/`. Field names and values below are the contract; `make k8s-check` fails if any is missing or a placeholder survives rendering.

## Files

| File | Kind(s) | Notes |
|---|---|---|
| `kustomization.yaml` | `kustomize.config.k8s.io/v1beta1 Kustomization` | `resources: [deployment.yaml, service.yaml, httproute.yaml]`; `labels: [{pairs: {managed-by: flux, flux-overlay-type: application}}]`; `generatorOptions: {disableNameSuffixHash: true, annotations: {kustomize.toolkit.fluxcd.io/prune: disabled}}`; `secretGenerator: [{name: __APP__-env, namespace: __NAMESPACE__, envs: [secrets/__APP__.sops.env]}]`. |
| `deployment.yaml` | `apps/v1 Deployment` | See field table. |
| `service.yaml` | `v1 Service` | `name: __APP__`, selector `app: __APP__`, port `http` 8080 → `targetPort: http`; annotation `external-dns.alpha.kubernetes.io/hostname: __HOST__`. |
| `httproute.yaml` | `gateway.networking.k8s.io/v1 HTTPRoute` | `name: __APP__-route`, `parentRefs: [{name: shared-gateway, namespace: ingress}]`, `hostnames: [__HOST__]`, one `PathPrefix /` rule, `backendRefs: [{name: __APP__, port: 8080}]`. |
| `secrets/__APP__.sops.env.example` | dotenv | `# encrypt with: sops --encrypt --age $AGE_RECIPIENT secrets/__APP__.sops.env`; example keys `DATABASE_URL=`, `OTEL_EXPORTER_OTLP_ENDPOINT=`; committed only as `.example`. |
| `README.md` | — | copy → replace → encrypt → commit → `flux reconcile kustomization roanoke`; lists placeholders and the `make k8s-check` command; points to fluxified's central `namespaces.yaml` and the per-namespace `docker-hub-pull-secret` ExternalSecret trio, which are deliberately not in this template. |

## Placeholders

`__APP__`, `__NAMESPACE__`, `__IMAGE__`, `__IMAGE_TAG__`, `__HOST__`. Nothing else matches `__[A-Z_]+__`. Example values used by `make k8s-check`: `example-service`, `example`, `mbround18/example-service`, `sha-0000000`, `example.boop.ninja`.

## `deployment.yaml` fields

```yaml
apiVersion: apps/v1
kind: Deployment
metadata: {name: __APP__, namespace: __NAMESPACE__, labels: {app: __APP__}}
spec:
  replicas: 1
  strategy: {type: Recreate}            # single replica; see guide for when to use RollingUpdate + leader election
  selector: {matchLabels: {app: __APP__}}
  template:
    metadata: {labels: {app: __APP__}}
    spec:
      imagePullSecrets: [{name: docker-hub-pull-secret}]
      securityContext:
        runAsNonRoot: true
        runAsUser: 65532
        runAsGroup: 65532
        fsGroup: 65532
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: app
          # Tags are bumped by hand; no image automation. Use the sha-<short> tag CI pushed.
          image: __IMAGE__:__IMAGE_TAG__
          ports: [{name: http, containerPort: 8080, protocol: TCP}]
          env:
            - {name: PORT, value: "8080"}
            - {name: POD_NAME,      valueFrom: {fieldRef: {fieldPath: metadata.name}}}
            - {name: POD_NAMESPACE, valueFrom: {fieldRef: {fieldPath: metadata.namespace}}}
            - {name: NODE_NAME,     valueFrom: {fieldRef: {fieldPath: spec.nodeName}}}
          envFrom: [{secretRef: {name: __APP__-env}}]
          securityContext:
            runAsNonRoot: true
            runAsUser: 65532
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
            seccompProfile: {type: RuntimeDefault}
          livenessProbe:  {httpGet: {path: /healthz, port: http}, periodSeconds: 30, timeoutSeconds: 2, failureThreshold: 3}
          readinessProbe: {httpGet: {path: /readyz,  port: http}, periodSeconds: 10, timeoutSeconds: 2, failureThreshold: 3}
          resources:
            requests: {cpu: 50m, memory: 128Mi}     # placeholders: tune per app
            limits:   {memory: 512Mi}
          volumeMounts: [{name: tmp, mountPath: /tmp}]
      volumes: [{name: tmp, emptyDir: {}}]
```

Differences from the fluxified bopomofo overlay, all intentional: readiness probes `/readyz` (bopomofo probes `/healthz` twice), explicit container `securityContext` (bopomofo relies on image defaults), `/tmp` `emptyDir` so `readOnlyRootFilesystem` does not break Rust `tempfile`, no PVC/Mongo/namespace/pull-secret bootstrap.

## `make k8s-check`

```make
k8s-check: ## Render templates/k8s with example values and validate
	@tmp=$$(mktemp -d); cp -r templates/k8s/. $$tmp; \
	  cp $$tmp/secrets/__APP__.sops.env.example $$tmp/secrets/example-service.sops.env; \
	  find $$tmp -type f -name '*.yaml' -exec sed -i 's/__APP__/example-service/g; s/__NAMESPACE__/example/g; s#__IMAGE__#mbround18/example-service#g; s/__IMAGE_TAG__/sha-0000000/g; s/__HOST__/example.boop.ninja/g' {} +; \
	  kustomize build $$tmp > $$tmp/rendered.yaml; \
	  ! grep -nE '__[A-Z_]+__' $$tmp/rendered.yaml; \
	  kubeconform -strict -kubernetes-version 1.33.0 -schema-location default \
	    -schema-location 'https://raw.githubusercontent.com/datreeio/CRDs-catalog/main/{{.Group}}/{{.ResourceKind}}_{{.ResourceAPIVersion}}.json' \
	    $$tmp/rendered.yaml; \
	  rm -rf $$tmp
```

Exit 1 on: kustomize error, surviving placeholder, kubeconform error. CI job `k8s-check` installs `kustomize` and `kubeconform` (SHA-pinned actions per 001 R8). SC-006 is verified by a CI step that deletes `readOnlyRootFilesystem` from a copy and asserts the check fails (`yq` assertion in the same job, not kubeconform).
