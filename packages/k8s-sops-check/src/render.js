// Rules 7 and 8 on one rendered environment (the output of `kustomize build`).
//
//   7. every object of a protected kind, and a Namespace while the environment still
//      renders one, carries `<pruneMarker>: disabled`;
//   8. with forbidNamespace (the environment no longer owns its namespace), the
//      render holds no Namespace at all.
//
// Like rules 1–6, findings name kinds and object names, never a value.

import { DEFAULT_PROTECTED_KINDS, DEFAULT_PRUNE_MARKER } from "./check.js";

/** @typedef {import("./check.js").Finding} Finding */
/** @typedef {import("./check.js").CheckOptions} CheckOptions */

/**
 * @typedef {Partial<CheckOptions> & { forbidNamespace?: boolean }} RenderOptions
 * `forbidNamespace` fails (rule 8) on any Namespace in the render.
 */

/**
 * @typedef {object} RenderedObject
 * @property {string} group
 * @property {string} kind
 * @property {string} name
 * @property {Map<string, string>} annotations
 */

/** @param {string} v */
const unquote = (v) => v.trim().replace(/^(["'])(.*)\1$/, "$2");

/**
 * The objects of a render: top-level kind, API group, name and annotations.
 * @param {string} yaml
 * @returns {RenderedObject[]}
 */
export function renderedObjects(yaml) {
  /** @type {RenderedObject[]} */
  const objects = [];
  for (const doc of yaml.split(/^---[ \t]*$/m)) {
    let apiVersion = "";
    let kind = "";
    let name = "";
    /** @type {Map<string, string>} */
    const annotations = new Map();
    let section = "";
    for (const line of doc.split("\n")) {
      const top = /^([A-Za-z]\w*):\s*(.*)$/.exec(line);
      if (top) {
        section = top[1] ?? "";
        if (section === "apiVersion") apiVersion = unquote(top[2] ?? "");
        if (section === "kind") kind = unquote(top[2] ?? "");
        continue;
      }
      if (section !== "metadata" && section !== "metadata.annotations") continue;
      const meta = /^ {2}([A-Za-z]\w*):\s*(.*)$/.exec(line);
      if (meta) {
        section = meta[1] === "annotations" ? "metadata.annotations" : "metadata";
        if (meta[1] === "name") name = unquote(meta[2] ?? "");
        continue;
      }
      const note = /^ {4}("[^"]+"|'[^']+'|[^\s:'"][^:]*):\s*(.*)$/.exec(line);
      if (section === "metadata.annotations" && note) annotations.set(unquote(note[1] ?? ""), unquote(note[2] ?? ""));
      else if (/^ {0,3}\S/.test(line)) section = "metadata";
    }
    if (!kind) continue;
    const group = apiVersion.includes("/") ? apiVersion.slice(0, apiVersion.indexOf("/")) : "";
    objects.push({ group, kind, name, annotations });
  }
  return objects;
}

/**
 * Rules 7 and 8 on one rendered environment, reported against `env`.
 * @param {string} env
 * @param {string} yaml
 * @param {RenderOptions} [opts]
 * @returns {Finding[]}
 */
export function checkRender(env, yaml, opts = {}) {
  const protectedKinds = opts.protectedKinds ?? new Set(DEFAULT_PROTECTED_KINDS);
  const marker = opts.pruneMarker ?? DEFAULT_PRUNE_MARKER;
  /** @type {Finding[]} */
  const findings = [];
  for (const o of renderedObjects(yaml)) {
    const id = `${o.kind}/${o.name || "(unnamed)"}`;
    const namespace = o.group === "" && o.kind === "Namespace";
    if (namespace && opts.forbidNamespace === true) {
      findings.push({ rule: 8, file: env, message: `${id}: this environment does not own its namespace; drop it from the render` });
      continue;
    }
    if (!namespace && !protectedKinds.has(`${o.group}/${o.kind}`)) continue;
    if (o.annotations.get(marker) !== "disabled") {
      findings.push({ rule: 7, file: env, message: `${id}: lacks ${marker}: disabled` });
    }
  }
  return findings;
}
