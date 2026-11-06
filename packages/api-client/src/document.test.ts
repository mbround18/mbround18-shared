import { describe, expect, expectTypeOf, it } from "vitest";
import type { TypedDocumentNode } from "@graphql-typed-document-node/core";

import { document } from "./document";
import { request } from "./lite";

describe("document", () => {
  it("parses once into a TypedDocumentNode whose R and V infer in request()", () => {
    const Q = document<{ q: number }, { a: number }>("query Q($a: Int!) { q(a: $a) }");
    expect(Q.kind).toBe("Document");
    expectTypeOf(Q).toEqualTypeOf<TypedDocumentNode<{ q: number }, { a: number }>>();
    expectTypeOf(request<{ q: number }, { a: number }>).parameter(0).toEqualTypeOf(Q);
    const call = () => request(Q, { a: 1 });
    expectTypeOf(call).returns.resolves.toEqualTypeOf<{ q: number }>();
    // @ts-expect-error wrong variable type is a compile error
    const bad = () => request(Q, { a: "x" });
    expect(typeof bad).toBe("function");
  });

  it("throws at call time on invalid source", () => {
    expect(() => document("not graphql {")).toThrow();
  });

  it("throws at call time on a document without an operation or fragment", () => {
    expect(() => document("type T { a: Int }")).toThrow(TypeError);
  });
});
