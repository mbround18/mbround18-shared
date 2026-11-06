import { useState } from "react";
import type { ReactNode } from "react";
import { DEFAULT_LOGIN_URL, GraphQLError, isUnauthenticatedCode, request } from "@mbround18/api-client";
import { signInHref, signOut, useMe } from "@mbround18/auth-client";
import { MeDocument } from "@mbround18/contracts";

import { liteFetch, store } from "../client";

/** Fire `n` concurrent `me` queries through the lite client (SC-006: one redirect, not ten). */
async function storm(n: number): Promise<void> {
  await Promise.allSettled(
    Array.from({ length: n }, async () => {
      try {
        await request(MeDocument, {}, undefined, { fetch: liteFetch });
      } catch (err) {
        // The lite client has no exchange: report GraphQL-level UNAUTHENTICATED to the store.
        if (err instanceof GraphQLError && err.errors.some((e) => isUnauthenticatedCode(e.extensions?.code))) {
          store.signal(DEFAULT_LOGIN_URL);
        }
        throw err;
      }
    }),
  );
}

export default function Home(): ReactNode {
  const { me, loading, error } = useMe();
  const [signedOut, setSignedOut] = useState(false);

  if (signedOut) {
    return (
      <section>
        <p data-testid="signed-out">Signed out.</p>
        <a href={signInHref(DEFAULT_LOGIN_URL, { pathname: "/", search: "", hash: "" })}>Sign in again</a>
      </section>
    );
  }
  if (loading) return <p>Loading…</p>;
  if (error !== undefined) return <p role="alert">Could not load the current user.</p>;

  return (
    <section>
      <h1>Example web</h1>
      {me === undefined ? (
        <p data-testid="anonymous">Login is off on this service.</p>
      ) : (
        <p>
          Signed in as <strong data-testid="display-name">{me.displayName ?? me.userId}</strong>
        </p>
      )}
      <button
        type="button"
        onClick={() => {
          void storm(10);
        }}
      >
        Storm
      </button>
      {me !== undefined && (
        <button
          type="button"
          onClick={() => {
            // The 303 to the IdP is opaque to fetch; end the app session and stay here.
            void signOut().then(() => {
              setSignedOut(true);
            });
          }}
        >
          Sign out
        </button>
      )}
    </section>
  );
}
