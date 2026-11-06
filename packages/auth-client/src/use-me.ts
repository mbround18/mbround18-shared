import { useEffect } from "react";
import { useQuery } from "urql";
import type { CombinedError, TypedDocumentNode } from "@urql/core";
import { AccessError, hasUnauthenticatedGraphQLError } from "@mbround18/api-client";
import { MeDocument } from "@mbround18/contracts";
import type { MeQuery } from "@mbround18/contracts";

import { clearSignedInBefore, markSignedInBefore } from "./signed-in-before";

/** The signed-in user as the contract's GraphQL `me` returns it. */
export type Me = NonNullable<MeQuery["me"]>;

type NoVariables = Record<string, never>;

/** The contract's `query Me`, re-exported so apps need only this package for the default. */
export { MeDocument };

export interface UseMeResult<T> {
  /** `undefined` while loading, when signed out, or on error. */
  readonly me: T | undefined;
  readonly loading: boolean;
  readonly error: CombinedError | undefined;
  readonly refetch: () => void;
}

function isUnauthenticated(error: CombinedError): boolean {
  const net = error.networkError;
  if (net instanceof AccessError) return net.code === "unauthenticated";
  return hasUnauthenticatedGraphQLError(error);
}

/** The signed-in user via GraphQL `me`; keeps the `signedInBefore` hint in step. */
export function useMe(): UseMeResult<Me>;
export function useMe<T>(query: TypedDocumentNode<{ me: T | null }, NoVariables>): UseMeResult<T>;
export function useMe<T>(
  query: TypedDocumentNode<{ me: T | null }, NoVariables> = MeDocument as unknown as TypedDocumentNode<
    { me: T | null },
    NoVariables
  >,
): UseMeResult<T> {
  const [result, reexecute] = useQuery({ query, variables: {} });
  const me = result.data?.me ?? undefined;
  const error = result.error;
  const signedIn = me !== undefined;
  const signedOut = error !== undefined && isUnauthenticated(error);

  useEffect(() => {
    if (signedIn) markSignedInBefore();
    else if (signedOut) clearSignedInBefore();
  }, [signedIn, signedOut]);

  return {
    me,
    loading: result.fetching,
    error,
    refetch: () => {
      reexecute({ requestPolicy: "network-only" });
    },
  };
}
