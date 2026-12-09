// Rules 1–6 over a file tree: one passing fixture per format, and one failing case
// per rule. Every failing case plants MARKER and asserts the finding names the file
// and the rule but never the value.

import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { checkFiles, DEFAULT_PROTECTED_KINDS, DEFAULT_PRUNE_MARKER, type Finding } from "./check.js";
import { BINARY, DOTENV, ENC, EXTRA, JSONFILE, KUSTOMIZATION, MARKER, Tree } from "./test-fixtures.ts";

let tree: Tree;

beforeEach(() => {
  tree = new Tree();
});

afterEach(() => {
  tree.dispose();
});

function check(): Finding[] {
  return checkFiles(tree.root, tree.listed());
}

function noMarker(findings: Finding[]): void {
  for (const f of findings) expect(`${f.file}: ${f.message}`).not.toContain(MARKER);
}

function fails(rule: number, path: string): Finding[] {
  const findings = check();
  expect(findings.some((f) => f.rule === rule && f.file === path), JSON.stringify(findings)).toBe(true);
  noMarker(findings);
  return findings;
}

function passes(): void {
  expect(check()).toEqual([]);
}

type Doc = Record<string, unknown> & { sops: { age: { recipient: string; enc: string }[] } };

describe("passing", () => {
  test("one passing file per format, to the recipients in .sops.yaml", () => {
    passes();
  });

  test("before the first ciphertext: no .sops.yaml and no .sops file passes", () => {
    tree.remove(".sops.yaml");
    for (const f of [DOTENV, JSONFILE, BINARY]) tree.remove(f);
    passes();
  });

  test("a ConfigMap with data, and a Secret YAML with neither data nor stringData, pass", () => {
    tree.put("k8s/dev/empty-secret.yaml", "apiVersion: v1\nkind: Secret\nmetadata:\n  name: filled-by-generator\ntype: Opaque\n");
    passes();
  });

  test("a listed file that does not exist is skipped", () => {
    expect(checkFiles(tree.root, [...tree.listed(), "k8s/dev/secrets/gone.env"])).toEqual([]);
  });

  test("the defaults are exported", () => {
    expect(DEFAULT_PRUNE_MARKER).toBe("kustomize.toolkit.fluxcd.io/prune");
    expect(DEFAULT_PROTECTED_KINDS).toEqual([
      "postgresql.cnpg.io/Cluster",
      "postgresql.cnpg.io/Database",
      "apps/StatefulSet",
      "/PersistentVolumeClaim",
    ]);
  });
});

describe("rule 1", () => {
  test("a file under secrets/ without the .sops infix", () => {
    tree.put("k8s/dev/secrets/gateway.env", `TOKEN=${MARKER}\n`);
    fails(1, "k8s/dev/secrets/gateway.env");
  });

  test("at any depth", () => {
    const path = "k8s/core/identity/provider/secrets/bootstrap/clients.json";
    tree.put(path, `[{"secret": "${MARKER}"}]\n`);
    fails(1, path);
  });
});

describe("*.example files", () => {
  test("a plaintext *.example under secrets/ is exempt from rules 1-3", () => {
    tree.put("k8s/dev/secrets/__APP__.sops.env.example", `# fill in, then encrypt\nDATABASE_URL=\nTOKEN=${MARKER}\n`);
    tree.put("k8s/dev/secrets/plain.env.example", `TOKEN=${MARKER}\n`);
    passes();
  });

  test("a *.example under secrets/ that is a Secret manifest still fails rule 5", () => {
    const path = "k8s/dev/secrets/leak.yaml.example";
    tree.put(path, `apiVersion: v1\nkind: Secret\nmetadata:\n  name: leak\nstringData:\n  token: ${MARKER}\n`);
    const findings = fails(5, path);
    expect(findings.filter((f) => f.rule <= 3)).toEqual([]);
  });
});

describe("rule 2", () => {
  test("a dotenv file without SOPS metadata", () => {
    tree.put(DOTENV, `TOKEN=${ENC}\n`);
    fails(2, DOTENV);
  });

  test("a dotenv file that does not parse", () => {
    tree.put(DOTENV, `${tree.read(DOTENV)}${MARKER}\n`);
    fails(2, DOTENV);
  });

  test("a JSON file that does not parse", () => {
    tree.put(JSONFILE, `{"auth": "${MARKER}"\n`);
    fails(2, JSONFILE);
  });

  test("a JSON file without a sops object", () => {
    const doc = tree.json(JSONFILE);
    delete doc.sops;
    doc.note = MARKER;
    tree.put(JSONFILE, JSON.stringify(doc));
    fails(2, JSONFILE);
  });

  test("a binary file without SOPS metadata", () => {
    tree.put(BINARY, `admin:${MARKER}\n`);
    fails(2, BINARY);
  });

  test("SOPS metadata without a MAC", () => {
    tree.put(DOTENV, `TOKEN=${MARKER}\n${tree.read(DOTENV).replace(/^sops_mac=.*\n/m, "")}`);
    fails(2, DOTENV);
  });
});

describe("rule 3", () => {
  test("one dotenv value that is not ENC[…]", () => {
    tree.put(DOTENV, `PLAIN_TOKEN=${MARKER}\n${tree.read(DOTENV)}`);
    const findings = fails(3, DOTENV);
    expect(findings.map((f) => f.message).join("\n")).toMatch(/PLAIN_TOKEN/);
  });

  test("an empty dotenv value passes, since sops has nothing to encrypt", () => {
    tree.put(DOTENV, `UNSET_KEY=\n${tree.read(DOTENV)}`);
    passes();
  });

  test("an empty JSON string passes, a whitespace one does not", () => {
    const doc = tree.json(JSONFILE);
    doc.unset = "";
    tree.put(JSONFILE, JSON.stringify(doc));
    passes();
    doc.unset = " ";
    tree.put(JSONFILE, JSON.stringify(doc));
    fails(3, JSONFILE);
  });

  test("a plaintext dotenv comment", () => {
    tree.put(DOTENV, `# token is ${MARKER}\n${tree.read(DOTENV)}`);
    fails(3, DOTENV);
  });

  test("one JSON leaf that is not ENC[…]", () => {
    const doc = tree.json(JSONFILE) as Doc & { clients: { redirect_uris: string[] }[] };
    const client = doc.clients[0];
    if (!client) throw new Error("fixture has no client");
    client.redirect_uris[1] = MARKER;
    tree.put(JSONFILE, JSON.stringify(doc));
    const findings = fails(3, JSONFILE);
    expect(findings.map((f) => f.message).join("\n")).toMatch(/clients\[0\]\.redirect_uris\[1\]/);
  });

  test("a JSON leaf that is a number, not a string", () => {
    const doc = tree.json(JSONFILE);
    doc.port = 8443;
    tree.put(JSONFILE, JSON.stringify(doc));
    fails(3, JSONFILE);
  });

  test("binary data that is not ENC[…]", () => {
    const doc = tree.json(BINARY);
    doc.data = MARKER;
    tree.put(BINARY, JSON.stringify(doc));
    fails(3, BINARY);
  });
});

describe("rule 4", () => {
  test("one recipient missing", () => {
    tree.put(DOTENV, tree.read(DOTENV).replace(/^sops_age__list_1__.*\n/gm, ""));
    fails(4, DOTENV);
  });

  test("one recipient extra", () => {
    const doc = tree.json(JSONFILE) as Doc;
    const first = doc.sops.age[0];
    if (!first) throw new Error("fixture has no recipient");
    doc.sops.age.push({ recipient: EXTRA, enc: first.enc });
    tree.put(JSONFILE, JSON.stringify(doc));
    fails(4, JSONFILE);
  });

  test("one recipient replaced, so the count still matches", () => {
    const doc = tree.json(BINARY) as Doc;
    const second = doc.sops.age[1];
    if (!second) throw new Error("fixture has no second recipient");
    second.recipient = EXTRA;
    tree.put(BINARY, JSON.stringify(doc));
    fails(4, BINARY);
  });

  test("a .sops file with no .sops.yaml to compare against", () => {
    tree.remove(".sops.yaml");
    fails(4, DOTENV);
  });

  test("explicit recipients in the options override .sops.yaml", () => {
    const findings = checkFiles(tree.root, tree.listed(), { recipients: new Set([EXTRA]) });
    expect(findings.filter((f) => f.rule === 4).map((f) => f.file)).toEqual([JSONFILE, DOTENV, BINARY].sort());
  });
});

describe("rule 5", () => {
  test("a kind: Secret YAML with data:", () => {
    const path = "k8s/dev/leak.yaml";
    tree.put(path, `apiVersion: v1\nkind: Secret\nmetadata:\n  name: leak\ndata:\n  token: ${Buffer.from(MARKER).toString("base64")}\n`);
    fails(5, path);
  });

  test("a kind: Secret YAML with stringData:, as the second document", () => {
    const path = "k8s/core/thing/manifests.yaml";
    tree.put(
      path,
      `apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: ok\ndata:\n  a: b\n---\napiVersion: v1\nkind: Secret\nmetadata:\n  name: leak\nstringData:\n  token: ${MARKER}\n`,
    );
    fails(5, path);
  });
});

describe("rule 6", () => {
  for (const remote of [
    "https://example.test/manifests/all.yaml",
    "http://example.test/all.yaml",
    "git@example.test:org/repo.git//deploy?ref=main",
    "github.com/org/repo//deploy?ref=v1",
  ]) {
    test(`a kustomization lists the remote resource ${remote.split(/[:/]/)[0] ?? remote}…`, () => {
      tree.put(KUSTOMIZATION, tree.read(KUSTOMIZATION).replace("  - ../app\n", `  - ../app\n  - ${remote}\n`));
      fails(6, KUSTOMIZATION);
    });
  }

  test("a remote component, quoted, in a nested kustomization", () => {
    const path = "k8s/core/thing/kustomization.yaml";
    tree.put(path, `kind: Kustomization\ncomponents:\n  - "https://example.test/component"\n`);
    fails(6, path);
  });

  test("a remote resource in a flow list", () => {
    tree.put(KUSTOMIZATION, `resources: [../app, "https://example.test/${MARKER}.yaml"]\n`);
    fails(6, KUSTOMIZATION);
  });
});

describe("output", () => {
  test("every rule at once: each named with its file, no value printed", () => {
    tree.put("k8s/dev/secrets/plain.env", `TOKEN=${MARKER}\n`);
    tree.put(BINARY, `admin:${MARKER}\n`);
    tree.put(DOTENV, `PLAIN_TOKEN=${MARKER}\n${tree.read(DOTENV)}`);
    const doc = tree.json(JSONFILE) as Doc;
    const first = doc.sops.age[0];
    if (!first) throw new Error("fixture has no recipient");
    doc.sops.age.push({ recipient: EXTRA, enc: first.enc });
    tree.put(JSONFILE, JSON.stringify(doc));
    tree.put("k8s/dev/leak.yaml", `kind: Secret\nstringData:\n  token: ${MARKER}\n`);
    tree.put(KUSTOMIZATION, `resources:\n  - https://example.test/${MARKER}.yaml\n`);
    const findings = check();
    expect(new Set(findings.map((f) => f.rule))).toEqual(new Set([1, 2, 3, 4, 5, 6]));
    noMarker(findings);
  });
});
