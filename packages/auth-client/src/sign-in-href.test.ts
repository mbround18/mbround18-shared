import { describe, expect, it } from "vitest";

import { signInHref } from "./sign-in-href";

const loc = { pathname: "/a", search: "?b=1", hash: "#c" };

describe("signInHref", () => {
  it("matches the spec example", () => {
    expect(signInHref("/auth/login", loc)).toBe("/auth/login?return_to=%2Fa%3Fb%3D1%23c");
  });

  it("appends with & when loginUrl already has a query", () => {
    expect(signInHref("/auth/login?silent=1", loc)).toBe(
      "/auth/login?silent=1&return_to=%2Fa%3Fb%3D1%23c",
    );
  });

  it("returns a loginUrl that already carries return_to unchanged", () => {
    expect(signInHref("/auth/login?return_to=%2Fx", loc)).toBe("/auth/login?return_to=%2Fx");
    expect(signInHref("/auth/login?a=1&return_to=%2Fx", loc)).toBe("/auth/login?a=1&return_to=%2Fx");
  });

  it("encodes exactly once", () => {
    const href = signInHref("/auth/login", { pathname: "/a b", search: "?q=%20", hash: "" });
    expect(href).toBe("/auth/login?return_to=%2Fa%20b%3Fq%3D%2520");
    const returned = new URL(href, "https://app.test").searchParams.get("return_to");
    expect(returned).toBe("/a b?q=%20");
  });

  it("accepts a same-origin location", () => {
    const href = signInHref("/auth/login", { ...loc, origin: "https://app.test" }, "https://app.test");
    expect(href).toBe("/auth/login?return_to=%2Fa%3Fb%3D1%23c");
  });

  it("throws RangeError for an off-origin location", () => {
    expect(() =>
      signInHref("/auth/login", { ...loc, origin: "https://evil.test" }, "https://app.test"),
    ).toThrow(new RangeError("off-origin location"));
  });

  it("throws RangeError for a loginUrl that is not a same-origin path", () => {
    expect(() => signInHref("https://evil.test/login", loc)).toThrow(RangeError);
    expect(() => signInHref("//evil.test/login", loc)).toThrow(RangeError);
  });
});
