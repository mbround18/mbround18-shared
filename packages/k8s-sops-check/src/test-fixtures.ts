// Synthetic fixtures for the tests. They were written by hand, not by `sops`: the
// "ciphertext" is base64 of the word `synthetic`, and the age recipients are dummies
// that no key matches. Nothing here decrypts to anything.
//
// MARKER is planted in every fixture tree, both as a plaintext value the check must
// flag and inside data it must ignore, and the tests assert it never appears in a
// finding message, stdout or stderr (no value is ever printed).

import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative } from "node:path";

export const MARKER = "PLANTED-7f3a";
export const ENC = "ENC[AES256_GCM,data:c3ludGhldGlj,iv:c3ludGhldGljLWl2,tag:c3ludGhldGljLXRhZw==,type:str]";
const ENC_BOOL = ENC.replace("type:str", "type:bool");
const ENC_COMMENT = ENC.replace("type:str", "type:comment");
const AGE_ENC = "-----BEGIN AGE ENCRYPTED FILE-----\\nc3ludGhldGljIGFnZSBzdGFuemE=\\n-----END AGE ENCRYPTED FILE-----\\n";

/** A dummy age recipient: `age1`, a word from the bech32 alphabet, padded to 58 characters. */
export function dummyRecipient(word: string): string {
  return `age1${word}${"q".repeat(58 - word.length)}`;
}

export const CLUSTER = dummyRecipient("cluster");
export const USER = dummyRecipient("user");
export const EXTRA = dummyRecipient("extra");

export const DOTENV = "k8s/dev/secrets/gateway.sops.env";
export const JSONFILE = "k8s/dev/secrets/dockerconfig.sops.json";
export const BINARY = "k8s/dev/secrets/ui-auth.sops";
export const KUSTOMIZATION = "k8s/dev/kustomization.yaml";

export const SOPS_YAML = [
  "# Two dummy age recipients that no key matches.",
  "creation_rules:",
  "  - path_regex: ^k8s/.*/secrets/.*\\.sops(\\..*)?$",
  "    age: >-",
  `      ${CLUSTER},`,
  `      ${USER}`,
  "",
].join("\n");

const OK_DOTENV = [
  `DATABASE_URL=${ENC}`,
  `API_TOKEN=${ENC}`,
  `#${ENC_COMMENT}`,
  `sops_age__list_0__map_enc=${AGE_ENC}`,
  `sops_age__list_0__map_recipient=${CLUSTER}`,
  `sops_age__list_1__map_enc=${AGE_ENC}`,
  `sops_age__list_1__map_recipient=${USER}`,
  "sops_lastmodified=2026-10-08T00:00:00Z",
  `sops_mac=${ENC}`,
  "sops_unencrypted_suffix=_unencrypted",
  "sops_version=3.10.2",
  "",
].join("\n");

function sopsMeta(): Record<string, unknown> {
  const enc = AGE_ENC.replaceAll("\\n", "\n");
  return {
    age: [
      { recipient: CLUSTER, enc },
      { recipient: USER, enc },
    ],
    lastmodified: "2026-10-08T00:00:00Z",
    mac: ENC,
    unencrypted_suffix: "_unencrypted",
    version: "3.10.2",
  };
}

const OK_JSON = JSON.stringify(
  {
    clients: [{ id: ENC, secret: ENC, redirect_uris: [ENC, ENC] }],
    enabled: ENC_BOOL,
    sops: sopsMeta(),
  },
  null,
  2,
);

const OK_BINARY = JSON.stringify({ data: ENC, sops: sopsMeta() }, null, "\t");

const OK_KUSTOMIZATION = [
  "apiVersion: kustomize.config.k8s.io/v1beta1",
  "kind: Kustomization",
  "resources:",
  "  - namespace.yaml",
  "  - ../app",
  "components:",
  "  - ../components/pod-defaults",
  "secretGenerator:",
  "  - name: gateway",
  "    envs:",
  `      - ${DOTENV.slice("k8s/dev/".length)}`,
  "",
].join("\n");

/** A temp-dir tree that passes every rule, with MARKER in a ConfigMap (plaintext there is fine). */
export class Tree {
  readonly root: string;

  constructor() {
    this.root = mkdtempSync(join(tmpdir(), "k8s-sops-check-"));
    this.put(".sops.yaml", SOPS_YAML);
    this.put(DOTENV, OK_DOTENV);
    this.put(JSONFILE, OK_JSON);
    this.put(BINARY, OK_BINARY);
    this.put(KUSTOMIZATION, OK_KUSTOMIZATION);
    this.put("k8s/dev/config.yaml", `apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: c\ndata:\n  KEY: ${MARKER}\n`);
  }

  put(path: string, content: string): void {
    mkdirSync(dirname(join(this.root, path)), { recursive: true });
    writeFileSync(join(this.root, path), content);
  }

  read(path: string): string {
    return readFileSync(join(this.root, path), "utf8");
  }

  json(path: string): Record<string, unknown> {
    return JSON.parse(this.read(path)) as Record<string, unknown>;
  }

  remove(path: string): void {
    rmSync(join(this.root, path));
  }

  /** What `git ls-files -co --exclude-standard k8s` would list. */
  listed(dir = "k8s"): string[] {
    const out: string[] = [];
    for (const entry of readdirSync(join(this.root, dir), { withFileTypes: true, recursive: true })) {
      if (entry.isFile()) out.push(relative(this.root, join(entry.parentPath, entry.name)));
    }
    return out.sort();
  }

  dispose(): void {
    rmSync(this.root, { recursive: true, force: true });
  }
}
