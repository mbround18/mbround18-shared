// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { CombinedError } from "@urql/core";
import type { Client, OperationResult } from "@urql/core";
import { Provider } from "urql";
import { document } from "@mbround18/api-client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { concat, fromValue, never } from "wonka";

import { SIGNED_IN_BEFORE_KEY } from "./constants";
import { useMe } from "./use-me";

afterEach(() => {
  cleanup();
  window.localStorage.clear();
});

function mockClient(result: Partial<OperationResult>): Client {
  return {
    // A real client keeps query sources open; an ending source would make urql clear `error`.
    executeQuery: vi.fn(() => concat([fromValue({ stale: false, hasNext: false, ...result }), never])),
    suspense: false,
  } as unknown as Client;
}

function Probe() {
  const { me, loading, error } = useMe();
  if (loading) return <p>loading</p>;
  if (error) return <p>error</p>;
  return <p>{me ? `hi ${me.displayName ?? me.userId}` : "anon"}</p>;
}

const Custom = document<{ me: { name: string } | null }>("query Custom { me { name } }");
function CustomProbe() {
  const { me } = useMe(Custom);
  return <p>{me?.name ?? "none"}</p>;
}

describe("useMe", () => {
  it("resolves me and sets the signed-in hint", async () => {
    const client = mockClient({
      data: { me: { userId: "https://idp.test#u1", email: null, displayName: "Ada", roles: ["user"] } },
    });
    render(
      <Provider value={client}>
        <Probe />
      </Provider>,
    );
    await waitFor(() => screen.getByText("hi Ada"));
    expect(window.localStorage.getItem(SIGNED_IN_BEFORE_KEY)).toBe("1");
  });

  it("removes the hint on an unauthenticated error", async () => {
    window.localStorage.setItem(SIGNED_IN_BEFORE_KEY, "1");
    const error = new CombinedError({
      graphQLErrors: [{ message: "authentication required", extensions: { code: "UNAUTHENTICATED" } }],
    });
    render(
      <Provider value={mockClient({ data: { me: null }, error })}>
        <Probe />
      </Provider>,
    );
    await waitFor(() => screen.getByText("error"));
    expect(window.localStorage.getItem(SIGNED_IN_BEFORE_KEY)).toBeNull();
  });

  it("accepts a custom document", async () => {
    render(
      <Provider value={mockClient({ data: { me: { name: "Grace" } } })}>
        <CustomProbe />
      </Provider>,
    );
    await waitFor(() => screen.getByText("Grace"));
  });
});
