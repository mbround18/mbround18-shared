import { Kind, parse } from "graphql";
import type { TypedDocumentNode } from "@graphql-typed-document-node/core";

/**
 * Parse `source` once into a typed document. Throws at call time (not request time) on a syntax
 * error or a document with no operation or fragment.
 */
export function document<R, V = Record<string, never>>(source: string): TypedDocumentNode<R, V> {
  const doc = parse(source);
  const executable = doc.definitions.some(
    (d) => d.kind === Kind.OPERATION_DEFINITION || d.kind === Kind.FRAGMENT_DEFINITION,
  );
  if (!executable) throw new TypeError("document(): source has no operation or fragment");
  return doc;
}
