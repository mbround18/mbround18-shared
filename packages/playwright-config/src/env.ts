import { existsSync } from "node:fs";
import path from "node:path";
import { config } from "dotenv";

export interface E2eEnvResult {
  /** Absolute path of the env file that was (or would have been) loaded. */
  readonly path: string;
  readonly loaded: boolean;
}

const PROJECT_NAME = /^[A-Za-z0-9_-][A-Za-z0-9._-]*$/;

/**
 * Load `<dir>/<project>.env` into `env` without overriding variables that are already set.
 *
 * - `project` set and file missing → throws `E2E env file not found: <path>`.
 * - `project` unset (or empty) → `default.env` if present, otherwise a no-op.
 * - `project` must be a bare file stem (`[A-Za-z0-9._-]`, no leading dot), so it cannot escape `dir`.
 */
export function loadE2eEnv(
  project?: string,
  dir = ".e2e-env",
  env: NodeJS.ProcessEnv = process.env,
): E2eEnvResult {
  const explicit = project !== undefined && project !== "";
  const name = explicit ? project : "default";
  if (!PROJECT_NAME.test(name)) {
    throw new Error(`Invalid E2E project name ${JSON.stringify(name)}: use letters, digits, '.', '_' or '-'`);
  }
  const file = path.resolve(dir, `${name}.env`);
  if (!existsSync(file)) {
    if (explicit) throw new Error(`E2E env file not found: ${file}`);
    return { path: file, loaded: false };
  }
  const result = config({ path: file, override: false, quiet: true, processEnv: env });
  if (result.error !== undefined) throw result.error;
  return { path: file, loaded: true };
}
