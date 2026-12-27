// Checks that a release was signed by its developer. `mbr-release-signing` does the same in Rust;
// both read crates/mbr-release-signing/fixtures/vectors.json.
import { createHash, createPublicKey, verify } from "node:crypto";

/** What gets signed: one list for the whole release. It names the repository and version, so a signature can't be moved to another. */
export interface Release {
  /** `owner/name`. */
  repo: string;
  version: string;
  /** `YYYY-MM-DD`. */
  date: string;
  /** Each asset's name and digest, the digest as `sha256` writes it. */
  files: Record<string, string>;
}

/** The release asset that lists the others. */
export const LIST = "release.json";
/** The release asset that holds the signature of `LIST`. */
export const SIGNATURE = "release.json.sig";
/** `ssh-keygen`'s `-n`. A signature made for anything else, such as a git commit, doesn't count. */
export const NAMESPACE = "release@mbround18";

const ARMOR = /^-----BEGIN SSH SIGNATURE-----([A-Za-z0-9+/= \t\r\n]+)-----END SSH SIGNATURE-----[ \t\r\n]*$/;
const MAGIC = Buffer.from("SSHSIG");
const HEADER = Buffer.concat([MAGIC, Buffer.from([0, 0, 0, 1])]);
const KEY_TYPE = Buffer.from("ssh-ed25519");
const HASH = Buffer.from("sha512");

/** `not-signed`: no trusted key signed it as a release. `not-a-release`: signed, but not a release list. `other-repo`: a release of another repository. */
export type ReleaseErrorCode = "not-signed" | "not-a-release" | "other-repo";

export class ReleaseError extends Error {
  override name = "ReleaseError";
  readonly code: ReleaseErrorCode;
  constructor(code: ReleaseErrorCode, message: string) {
    super(message);
    this.code = code;
  }
}

/** `sha256:` and the digest of `data` in hex, as `Release.files` holds it. */
export const sha256 = (data: Uint8Array): string => `sha256:${createHash("sha256").update(data).digest("hex")}`;

/**
 * Whether `armored`, from `ssh-keygen -Y sign`, is a signature of `data` by one of `keys` for `namespace`.
 * Keys are lines from a `.pub` file. Only Ed25519 keys and SHA-512 digests count. Anything malformed is a no.
 */
export function isSigned(data: Uint8Array, armored: string, keys: readonly string[], namespace: string): boolean {
  try {
    return check(data, armored, keys, namespace);
  } catch {
    return false; // Not a signature at all.
  }
}

/**
 * Reads a release's list, once sure one of `keys` signed it and that it is for `repo` (`owner/name`, matched exactly).
 * An older release is still validly signed, so compare `version` with what is installed. Throws `ReleaseError`.
 */
export function openRelease(list: Uint8Array, signature: string, repo: string, keys: readonly string[]): Release {
  if (!isSigned(list, signature, keys, NAMESPACE)) {
    throw new ReleaseError("not-signed", "its signature is not the developer's");
  }
  const release = parse(list);
  if (!isRelease(release)) throw new ReleaseError("not-a-release", "it is signed, but is not a release list");
  if (release.repo !== repo) throw new ReleaseError("other-repo", `it was signed for ${release.repo}`);
  return release;
}

/** The format: https://github.com/openssh/openssh-portable/blob/master/PROTOCOL.sshsig */
function check(data: Uint8Array, armored: string, keys: readonly string[], namespace: string): boolean {
  const blob = base64(ARMOR.exec(armored)?.[1]?.replace(/[ \t\r\n]/g, ""));
  if (!blob?.subarray(0, HEADER.length).equals(HEADER)) return false;
  const [key, space, reserved, hash, signature] = fields(blob.subarray(HEADER.length), 5);
  if (!key || !space || !reserved || !hash || !signature) return false;
  if (namespace === "" || !space.equals(Buffer.from(namespace)) || !hash.equals(HASH)) return false;
  if (!keys.some((line) => base64(line.trim().split(/\s+/)[1])?.equals(key))) return false;

  const [keyType, point] = fields(key, 2);
  const [signatureType, bytes] = fields(signature, 2);
  if (!keyType?.equals(KEY_TYPE) || !point || !signatureType?.equals(KEY_TYPE) || !bytes) return false;
  const digest = createHash("sha512").update(data).digest();
  const signed = Buffer.concat([MAGIC, ...[space, reserved, hash, digest].flatMap((part) => [length(part), part])]);
  const jwk = { kty: "OKP", crv: "Ed25519", x: point.toString("base64url") };
  return verify(null, signed, createPublicKey({ key: jwk, format: "jwk" }), bytes);
}

/** Node skips what isn't base64, so the text has to be what the bytes encode to. */
function base64(text: string | undefined): Buffer | undefined {
  if (!text) return undefined;
  const bytes = Buffer.from(text, "base64");
  return bytes.toString("base64") === text ? bytes : undefined;
}

function length(part: Buffer): Buffer {
  const bytes = Buffer.alloc(4);
  bytes.writeUInt32BE(part.length);
  return bytes;
}

/** Splits `data` into exactly `count` of SSH's length-prefixed fields. */
function fields(data: Buffer, count: number): Buffer[] {
  const found: Buffer[] = [];
  let at = 0;
  for (let i = 0; i < count; i++) {
    const end = at + 4 + data.readUInt32BE(at);
    if (end > data.length) throw new RangeError("cut short");
    found.push(data.subarray(at + 4, end));
    at = end;
  }
  if (at !== data.length) throw new RangeError("too long");
  return found;
}

function parse(list: Uint8Array): unknown {
  try {
    return JSON.parse(new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(list));
  } catch {
    return undefined;
  }
}

function isRelease(value: unknown): value is Release {
  if (typeof value !== "object" || value === null) return false;
  const { repo, version, date, files } = value as Record<string, unknown>;
  return (
    [repo, version, date].every((text) => typeof text === "string") &&
    typeof files === "object" &&
    files !== null &&
    !Array.isArray(files) &&
    Object.values(files).every((digest) => typeof digest === "string")
  );
}
