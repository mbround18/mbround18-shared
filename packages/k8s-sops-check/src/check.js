// The plaintext guard for a Kubernetes tree: rules 1–6 over a list of files.
//
//   1. a file under a secrets/ directory lacks the .sops infix;
//   2. a .sops file is missing SOPS metadata, or does not parse in its format;
//   3. any non-empty value in it is not ENC[AES256_GCM,…];
//   4. its age recipients differ from <root>/.sops.yaml's set;
//   5. any YAML is a kind: Secret with data: or stringData:;
//   6. any kustomization lists a remote resource.
//
// A file ending in .example is a template: it is exempt from rules 1–3, and is still
// read for rule 5 (a Secret manifest is never acceptable, not even as an example).
//
// Findings name files, rule numbers and key names, never a value. Nothing is
// decrypted and no key is needed. Rules 7 and 8 (renders) live in render.js.
//
// Plain JavaScript with JSDoc types, not TypeScript: Node refuses to strip types
// from files under node_modules, and consumers run this from there.

import { existsSync, readFileSync } from "node:fs";
import { basename, join } from "node:path";

/**
 * @typedef {object} Finding
 * @property {number} rule The rule number, 1 to 8.
 * @property {string} file The file (relative to the root) or, in render mode, the environment.
 * @property {string} message Names keys, kinds or object ids only, never a value.
 */

/**
 * @typedef {object} CheckOptions
 * @property {string} root The directory the listed files are relative to.
 * @property {Set<string> | null} recipients The age recipients every .sops file must be encrypted to; null when there is no `.sops.yaml`.
 * @property {Set<string>} protectedKinds `group/Kind` pairs (`/Kind` for the core group) that must carry `<pruneMarker>: disabled` in a render.
 * @property {string} pruneMarker The annotation key that turns pruning off.
 */

/**
 * Kinds holding data that must never be pruned, as `group/Kind` (the core group is empty).
 * @type {readonly string[]}
 */
export const DEFAULT_PROTECTED_KINDS = Object.freeze([
  "postgresql.cnpg.io/Cluster",
  "postgresql.cnpg.io/Database",
  "apps/StatefulSet",
  "/PersistentVolumeClaim",
]);

export const DEFAULT_PRUNE_MARKER = "kustomize.toolkit.fluxcd.io/prune";

const SOPS_NAME = /\.sops(\.[^./]+)?$/;
export const IN_SECRETS = /(^|\/)secrets\//;
const EXAMPLE = /\.example$/;
const ENC = /^ENC\[AES256_GCM,data:[A-Za-z0-9+/=]*,iv:[A-Za-z0-9+/=]+,tag:[A-Za-z0-9+/=]+,type:(str|int|float|bool|bytes|comment)\]$/;
const AGE_KEY = /\bage1[02-9ac-hj-np-z]{58}\b/g;
const REMOTE = /^(https?:\/\/|git@|github\.com\/)/;
const KUSTOMIZATION = /(^|\/)(kustomization\.ya?ml|Kustomization)$/;

/** @typedef {"dotenv" | "json" | "binary"} Format */

/**
 * The format SOPS and kustomize pick for a path: by extension.
 * @param {string} path
 * @returns {Format}
 */
export function formatOf(path) {
  if (path.endsWith(".env")) return "dotenv";
  if (path.endsWith(".json")) return "json";
  return "binary";
}

/**
 * The age recipients in `<root>/.sops.yaml`, or null when there is no such file.
 * @param {string} root
 * @returns {Set<string> | null}
 */
export function recipientsOf(root) {
  const path = join(root, ".sops.yaml");
  if (!existsSync(path)) return null;
  const text = readFileSync(path, "utf8")
    .split("\n")
    .map((line) => line.replace(/(^|\s)#.*$/, ""))
    .join("\n");
  return new Set(text.match(AGE_KEY) ?? []);
}

/**
 * @typedef {object} Parsed
 * @property {[string, unknown][]} values Every value outside the SOPS metadata, by key name or path.
 * @property {{ version: unknown, mac: unknown, recipients: unknown[] } | null} meta Present when the file carries SOPS metadata.
 */

/**
 * @param {string} text
 * @returns {Parsed | string}
 */
function parseDotenv(text) {
  /** @type {[string, unknown][]} */
  const values = [];
  /** @type {Map<string, string>} */
  const sops = new Map();
  const lines = text.split("\n");
  for (const [i, line] of lines.entries()) {
    if (line.trim() === "") continue;
    if (line.startsWith("#")) {
      values.push([`comment on line ${String(i + 1)}`, line.slice(1)]);
      continue;
    }
    const match = /^([A-Za-z_][A-Za-z0-9_.-]*)=(.*)$/.exec(line);
    const key = match?.[1];
    const value = match?.[2];
    if (key === undefined || value === undefined) return `line ${String(i + 1)} is not KEY=value`;
    if (key.startsWith("sops_")) sops.set(key, value);
    else values.push([key, value]);
  }
  if (!sops.has("sops_version") && !sops.has("sops_mac")) return { values, meta: null };
  const recipients = [...sops.entries()].filter(([key]) => /^sops_age__list_\d+__map_recipient$/.test(key)).map(([, value]) => value);
  return { values, meta: { version: sops.get("sops_version"), mac: sops.get("sops_mac"), recipients } };
}

/**
 * @param {unknown} value
 * @param {string} path
 * @param {[string, unknown][]} out
 */
function leaves(value, path, out) {
  if (Array.isArray(value)) {
    value.forEach((/** @type {unknown} */ v, i) => {
      leaves(v, `${path}[${String(i)}]`, out);
    });
  } else if (value !== null && typeof value === "object") {
    for (const [k, v] of Object.entries(value)) leaves(v, path ? `${path}.${k}` : k, out);
  } else out.push([path || "(root)", value]);
}

/**
 * @param {string} text
 * @param {boolean} binary
 * @returns {Parsed | string}
 */
function parseJson(text, binary) {
  /** @type {unknown} */
  let doc;
  try {
    doc = JSON.parse(text);
  } catch {
    return binary ? "not a SOPS binary file (no JSON envelope)" : "does not parse as JSON";
  }
  if (doc === null || typeof doc !== "object" || Array.isArray(doc)) return "the top level is not an object";
  const { sops, ...rest } = /** @type {Record<string, unknown>} */ (doc);
  if (binary && !("data" in rest)) return "no data field";
  /** @type {[string, unknown][]} */
  const values = [];
  leaves(rest, "", values);
  if (sops === null || typeof sops !== "object") return { values, meta: null };
  const s = /** @type {Record<string, unknown>} */ (sops);
  /** @type {unknown[]} */
  const age = Array.isArray(s.age) ? s.age : [];
  const recipients = age.map((a) => (a !== null && typeof a === "object" ? /** @type {Record<string, unknown>} */ (a).recipient : undefined));
  return { values, meta: { version: s.version, mac: s.mac, recipients } };
}

/**
 * Rules 2–4 for one .sops file.
 * @param {string} file
 * @param {string} text
 * @param {Set<string> | null} recipients
 * @returns {Finding[]}
 */
function checkSopsFile(file, text, recipients) {
  const format = formatOf(file);
  const parsed = format === "dotenv" ? parseDotenv(text) : parseJson(text, format === "binary");
  if (typeof parsed === "string") return [{ rule: 2, file, message: `does not parse as SOPS ${format}: ${parsed}` }];
  if (!parsed.meta) return [{ rule: 2, file, message: `no SOPS metadata (${format})` }];
  const { version, mac, recipients: theirs } = parsed.meta;
  /** @type {string[]} */
  const missing = [];
  if (typeof version !== "string" || version === "") missing.push("version");
  if (typeof mac !== "string" || !ENC.test(mac)) missing.push("MAC");
  if (theirs.length === 0 || theirs.some((r) => typeof r !== "string")) missing.push("age recipients");
  if (missing.length > 0) return [{ rule: 2, file, message: `SOPS metadata lacks ${missing.join(", ")}` }];

  /** @type {Finding[]} */
  const findings = [];
  for (const [key, value] of parsed.values) {
    // sops leaves an empty value as it is: there is nothing to encrypt, and an
    // unset key says only that it is unset.
    if (value === "") continue;
    if (typeof value !== "string" || !ENC.test(value)) {
      findings.push({ rule: 3, file, message: `${key} is not ENC[AES256_GCM,…]` });
    }
  }
  if (recipients === null) {
    findings.push({ rule: 4, file, message: "no .sops.yaml at the root to compare its recipients against" });
  } else {
    const set = new Set(/** @type {string[]} */ (theirs));
    const lacking = [...recipients].filter((r) => !set.has(r));
    const extra = [...set].filter((r) => !recipients.has(r));
    if (lacking.length > 0 || extra.length > 0 || set.size !== theirs.length) {
      findings.push({
        rule: 4,
        file,
        message: `recipients differ from .sops.yaml: ${String(lacking.length)} missing (${lacking.join(", ") || "-"}), ${String(extra.length)} extra (${extra.join(", ") || "-"})`,
      });
    }
  }
  return findings;
}

/**
 * Rule 5: a YAML document that is a Secret holding data.
 * @param {string} file
 * @param {string} text
 * @returns {Finding[]}
 */
function checkSecretYaml(file, text) {
  /** @type {Finding[]} */
  const findings = [];
  text.split(/^---.*$/m).forEach((doc, i) => {
    if (!/^kind:\s*["']?Secret["']?\s*(#.*)?$/m.test(doc)) return;
    const field = /^(data|stringData):/m.exec(doc)?.[1];
    if (field) {
      findings.push({ rule: 5, file, message: `document ${String(i + 1)} is a kind: Secret with ${field}: (use a secretGenerator on a .sops file)` });
    }
  });
  return findings;
}

/** @param {string} s */
const unquote = (s) => s.trim().replace(/^["']|["']$/g, "");

/**
 * Rule 6: a remote entry under resources, components, bases or crds.
 * @param {string} file
 * @param {string} text
 * @returns {Finding[]}
 */
function checkKustomization(file, text) {
  /** @type {Finding[]} */
  const findings = [];
  let listing = false;
  text.split("\n").forEach((line, i) => {
    const top = /^([A-Za-z]+):\s*(.*)$/.exec(line);
    if (top) {
      const key = top[1] ?? "";
      listing = /^(resources|components|bases|crds)$/.test(key);
      const flow = /^\[(.*)\]/.exec(top[2] ?? "")?.[1];
      if (listing && flow !== undefined && flow.split(",").some((e) => REMOTE.test(unquote(e)))) {
        findings.push({ rule: 6, file, message: `line ${String(i + 1)}: ${key} lists a remote resource; apply only what is in this commit` });
      }
      return;
    }
    const item = /^\s*-\s+(.*)$/.exec(line)?.[1];
    if (listing && item !== undefined && REMOTE.test(unquote(item.replace(/\s+#.*$/, "")))) {
      findings.push({ rule: 6, file, message: `line ${String(i + 1)}: lists a remote resource; apply only what is in this commit` });
    }
  });
  return findings;
}

/**
 * Rules 1–6 over the listed files, which are paths relative to `root`. A listed path
 * that does not exist is skipped. `opts.recipients`, when given, replaces the set
 * read from `<root>/.sops.yaml`.
 * @param {string} root
 * @param {string[]} files
 * @param {Partial<CheckOptions>} [opts]
 * @returns {Finding[]}
 */
export function checkFiles(root, files, opts = {}) {
  const recipients = opts.recipients !== undefined ? opts.recipients : recipientsOf(root);
  /** @type {Finding[]} */
  const findings = [];
  for (const file of [...files].sort()) {
    const path = join(root, file);
    if (!existsSync(path)) continue;
    if (EXAMPLE.test(file)) {
      findings.push(...checkSecretYaml(file, readFileSync(path, "utf8")));
      continue;
    }
    if (IN_SECRETS.test(file)) {
      if (!SOPS_NAME.test(basename(file))) {
        findings.push({ rule: 1, file, message: "under secrets/ without the .sops infix; encrypt it, or keep it untracked" });
        continue;
      }
      findings.push(...checkSopsFile(file, readFileSync(path, "utf8"), recipients));
      continue;
    }
    if (/\.ya?ml$/.test(file)) {
      const text = readFileSync(path, "utf8");
      findings.push(...checkSecretYaml(file, text));
      if (KUSTOMIZATION.test(file)) findings.push(...checkKustomization(file, text));
    }
  }
  return findings;
}
