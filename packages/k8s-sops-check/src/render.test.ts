// Rules 7 and 8 on one rendered environment (kustomize build output).

import { describe, expect, test } from "vitest";
import type { Finding } from "./check.js";
import { checkRender } from "./render.js";
import { MARKER } from "./test-fixtures.ts";

const PROTECT = "  annotations:\n    kustomize.toolkit.fluxcd.io/prune: disabled\n";

function object(apiVersion: string, kind: string, name: string, annotated: boolean): string {
  return [
    `apiVersion: ${apiVersion}`,
    `kind: ${kind}`,
    "metadata:",
    `${annotated ? PROTECT : ""}  labels:`,
    `    app.kubernetes.io/part-of: example`,
    `    planted: ${MARKER}`,
    `  name: ${name}`,
    "  namespace: example-core",
    "spec:",
    "  replicas: 1",
    `  note: ${MARKER}`,
    "",
  ].join("\n");
}

const NAMESPACE = "apiVersion: v1\nkind: Namespace\nmetadata:\n  name: example-core\n";

const DATA_KINDS: [string, string, string][] = [
  ["postgresql.cnpg.io/v1", "Cluster", "example-pg"],
  ["postgresql.cnpg.io/v1", "Database", "identity-dev"],
  ["apps/v1", "StatefulSet", "objectstore"],
  ["v1", "PersistentVolumeClaim", "data-objectstore-0"],
];

function render(objects: string[], opts: Parameters<typeof checkRender>[2] = {}): Finding[] {
  const findings = checkRender("core", objects.join("---\n"), opts);
  for (const f of findings) expect(f.message).not.toContain(MARKER);
  return findings;
}

function text(findings: Finding[]): string {
  return findings.map((f) => `rule ${String(f.rule)}: ${f.file}: ${f.message}`).join("\n");
}

test("every data kind carrying the prune opt-out passes, beside other kinds", () => {
  const objects = [
    ...DATA_KINDS.map(([api, kind, name]) => object(api, kind, name, true)),
    object("apps/v1", "Deployment", "gateway", false),
    object("v1", "Service", "objectstore", false),
  ];
  expect(render(objects, { forbidNamespace: true })).toEqual([]);
});

describe("rule 7", () => {
  for (const [, kind, name] of DATA_KINDS) {
    test(`a ${kind} without kustomize.toolkit.fluxcd.io/prune: disabled`, () => {
      const findings = render(DATA_KINDS.map(([a, k, n]) => object(a, k, n, k !== kind)));
      expect(findings).toHaveLength(1);
      expect(text(findings)).toMatch(new RegExp(`rule 7: core: ${kind}/${name}`));
    });
  }

  test("the annotation under labels, or with another value, does not count", () => {
    const underLabels = object("apps/v1", "StatefulSet", "nats", false).replace(
      "    app.kubernetes.io/part-of: example\n",
      "    app.kubernetes.io/part-of: example\n    kustomize.toolkit.fluxcd.io/prune: disabled\n",
    );
    const enabled = object("apps/v1", "StatefulSet", "objectstore", true).replace("prune: disabled", "prune: enabled");
    const out = text(render([underLabels, enabled]));
    expect(out).toMatch(/StatefulSet\/nats/);
    expect(out).toMatch(/StatefulSet\/objectstore/);
  });

  test("a kind named Cluster from another API group is not a data kind", () => {
    expect(render([object("example.test/v1", "Cluster", "other", false)])).toEqual([]);
  });

  test("--protected-kinds replaces the default set", () => {
    const objects = [object("apps/v1", "StatefulSet", "objectstore", false), object("apps/v1", "Deployment", "gateway", false)];
    const findings = render(objects, { protectedKinds: new Set(["apps/Deployment"]) });
    expect(text(findings)).toMatch(/rule 7: core: Deployment\/gateway/);
    expect(findings).toHaveLength(1);
  });

  test("--prune-marker replaces the default annotation key", () => {
    const marked = object("apps/v1", "StatefulSet", "objectstore", true).replace("kustomize.toolkit.fluxcd.io/prune", "example.test/prune");
    expect(render([marked], { pruneMarker: "example.test/prune" })).toEqual([]);
    const findings = render([object("apps/v1", "StatefulSet", "objectstore", true)], { pruneMarker: "example.test/prune" });
    expect(text(findings)).toMatch(/rule 7: core: StatefulSet\/objectstore: lacks example\.test\/prune: disabled/);
  });
});

describe("rule 8", () => {
  test("a render containing a Namespace, once the environment has dropped it", () => {
    const findings = render([NAMESPACE, object("apps/v1", "StatefulSet", "objectstore", true)], { forbidNamespace: true });
    expect(findings).toHaveLength(1);
    expect(text(findings)).toMatch(/rule 8: core: Namespace\/example-core/);
  });

  test("not yet on: a Namespace must still carry the prune opt-out", () => {
    expect(text(render([NAMESPACE]))).toMatch(/rule 7: core: Namespace\/example-core/);
    expect(render([NAMESPACE.replace("metadata:\n", `metadata:\n${PROTECT}`)])).toEqual([]);
  });
});
