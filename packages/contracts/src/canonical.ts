// Canonical SDL and its hash, byte for byte the same as Rust `mbr_graphql_axum::contract::CanonicalSdl`
// (rules: specs/010-graphql-flags/contracts/schema-export.md). Imported by scripts/contract-hash.ts
// and the tests; exposed as the "./canonical" subpath, not from the root entry (it pulls in `parse`).
import { Kind, parse, print } from "graphql";
import type {
  ConstValueNode,
  FieldDefinitionNode,
  InputValueDefinitionNode,
  NamedTypeNode,
  OperationTypeDefinitionNode,
} from "graphql";

const OPERATIONS = ["query", "mutation", "subscription"] as const;
const encoder = new TextEncoder();

/** Bytewise (UTF-8) order, as Rust sorts `String`s. */
function byteCompare(a: string, b: string): number {
  const x = encoder.encode(a);
  const y = encoder.encode(b);
  const n = Math.min(x.length, y.length);
  for (let i = 0; i < n; i += 1) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);
    if (d !== 0) return d;
  }
  return x.length - y.length;
}

function hex4(code: number): string {
  return code.toString(16).toUpperCase().padStart(4, "0");
}

/** graphql-js `print` escaping: `\" \\ \b \f \n \r \t`, `\uXXXX` for other C0 and U+007F..U+009F. */
function writeString(s: string): string {
  let out = '"';
  for (const ch of s) {
    const code = ch.codePointAt(0) ?? 0;
    switch (ch) {
      case '"':
        out += '\\"';
        break;
      case "\\":
        out += "\\\\";
        break;
      case "\b":
        out += "\\b";
        break;
      case "\f":
        out += "\\f";
        break;
      case "\n":
        out += "\\n";
        break;
      case "\r":
        out += "\\r";
        break;
      case "\t":
        out += "\\t";
        break;
      default:
        out += code < 0x20 || (code >= 0x7f && code <= 0x9f) ? `\\u${hex4(code)}` : ch;
    }
  }
  return `${out}"`;
}

/** Rust prints a parsed float through serde_json: integral values keep a `.0`. */
function writeFloat(raw: string): string {
  const n = Number(raw);
  return Number.isInteger(n) && Math.abs(n) < 1e16 ? `${String(n)}.0` : String(n);
}

function writeValue(v: ConstValueNode): string {
  switch (v.kind) {
    case Kind.NULL:
      return "null";
    case Kind.INT:
      return String(BigInt(v.value));
    case Kind.FLOAT:
      return writeFloat(v.value);
    case Kind.STRING:
      return writeString(v.value);
    case Kind.BOOLEAN:
      return v.value ? "true" : "false";
    case Kind.ENUM:
      return v.value;
    case Kind.LIST:
      return `[${v.values.map(writeValue).join(", ")}]`;
    case Kind.OBJECT: {
      const fields = [...v.fields].sort((a, b) => byteCompare(a.name.value, b.name.value));
      return `{${fields.map((f) => `${f.name.value}: ${writeValue(f.value)}`).join(", ")}}`;
    }
  }
}

function inputValue(v: InputValueDefinitionNode): string {
  const head = `${v.name.value}: ${print(v.type)}`;
  return v.defaultValue === undefined ? head : `${head} = ${writeValue(v.defaultValue)}`;
}

function fieldLines(owner: string, fields: readonly FieldDefinitionNode[] | undefined, out: string[]): void {
  for (const f of fields ?? []) {
    const args = (f.arguments ?? []).map(inputValue).sort(byteCompare);
    const list = args.length === 0 ? "" : `(${args.join(", ")})`;
    out.push(`${owner}.${f.name.value}${list}: ${print(f.type)}`);
  }
}

function implementsLines(
  kind: string,
  name: string,
  ifaces: readonly NamedTypeNode[] | undefined,
  out: string[],
): void {
  for (const i of ifaces ?? []) out.push(`${kind} ${name} implements ${i.name.value}`);
}

function schemaLines(ops: readonly OperationTypeDefinitionNode[] | undefined, out: string[]): void {
  for (const op of ops ?? []) out.push(`schema.${op.operation} = ${op.type.name.value}`);
}

/**
 * The canonical form of `sdl`: sorted, de-duplicated fact lines, each ending in `\n`.
 * Descriptions, directives and directive definitions are dropped; extensions fold into their type.
 *
 * @throws {import("graphql").GraphQLError} when `sdl` does not parse.
 */
export function canonicalSdl(sdl: string): string {
  const doc = parse(sdl.replaceAll("\r\n", "\n"), { noLocation: true });
  const lines: string[] = [];
  const typeNames = new Set<string>();
  let schemaBlock = false;
  for (const def of doc.definitions) {
    switch (def.kind) {
      case Kind.SCHEMA_DEFINITION:
      case Kind.SCHEMA_EXTENSION:
        schemaBlock = true;
        schemaLines(def.operationTypes, lines);
        break;
      case Kind.SCALAR_TYPE_DEFINITION:
      case Kind.SCALAR_TYPE_EXTENSION:
        typeNames.add(def.name.value);
        lines.push(`scalar ${def.name.value}`);
        break;
      case Kind.OBJECT_TYPE_DEFINITION:
      case Kind.OBJECT_TYPE_EXTENSION:
        typeNames.add(def.name.value);
        lines.push(`type ${def.name.value}`);
        implementsLines("type", def.name.value, def.interfaces, lines);
        fieldLines(def.name.value, def.fields, lines);
        break;
      case Kind.INTERFACE_TYPE_DEFINITION:
      case Kind.INTERFACE_TYPE_EXTENSION:
        typeNames.add(def.name.value);
        lines.push(`interface ${def.name.value}`);
        implementsLines("interface", def.name.value, def.interfaces, lines);
        fieldLines(def.name.value, def.fields, lines);
        break;
      case Kind.UNION_TYPE_DEFINITION:
      case Kind.UNION_TYPE_EXTENSION:
        typeNames.add(def.name.value);
        for (const m of def.types ?? []) lines.push(`union ${def.name.value} = ${m.name.value}`);
        break;
      case Kind.ENUM_TYPE_DEFINITION:
      case Kind.ENUM_TYPE_EXTENSION:
        typeNames.add(def.name.value);
        lines.push(`enum ${def.name.value}`);
        for (const v of def.values ?? []) lines.push(`enum ${def.name.value}.${v.name.value}`);
        break;
      case Kind.INPUT_OBJECT_TYPE_DEFINITION:
      case Kind.INPUT_OBJECT_TYPE_EXTENSION:
        typeNames.add(def.name.value);
        lines.push(`input ${def.name.value}`);
        for (const f of def.fields ?? []) lines.push(`${def.name.value}.${inputValue(f)}`);
        break;
      default:
        // Directive definitions are dropped; executable definitions cannot appear in an SDL file
        // that the Rust parser accepts, so they are ignored here too.
        break;
    }
  }
  if (!schemaBlock) {
    const implicit = { query: "Query", mutation: "Mutation", subscription: "Subscription" } as const;
    for (const op of OPERATIONS) {
      if (typeNames.has(implicit[op])) lines.push(`schema.${op} = ${implicit[op]}`);
    }
  }
  const unique = [...new Set(lines)].sort(byteCompare);
  return unique.map((l) => `${l}\n`).join("");
}

/** Lowercase hex SHA-256 of {@link canonicalSdl}: the value of `CONTRACT_SDL_HASH`. */
export async function sdlHash(sdl: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", encoder.encode(canonicalSdl(sdl)));
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}
