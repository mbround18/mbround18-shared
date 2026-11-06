import { useEffect } from "react";
import { useQuery } from "urql";
import type { CombinedError, TypedDocumentNode } from "@urql/core";
import { AccessError, document, hasUnauthenticatedGraphQLError } from "@mbround18/api-client";

import { clearSignedInBefore, markSignedInBefore } from "./signed-in-before";

export interface Me {
  readonly id: string;
  readonly displayName: string;
  readonly signedInAt: string;
}

type NoVariables = Record<string, never>;

// TODO(012): switch to @mbround18/contracts MeDocument
export const MeDocument: TypedDocumentNode<{ me: Me | null }, NoVariables> = document<
  { me: Me | null },
  NoVariables
>("query Me { me { id displayName signedInAt } }");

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
