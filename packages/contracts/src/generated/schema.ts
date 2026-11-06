export type Maybe<T> = T | null;
export type InputMaybe<T> = Maybe<T>;
/** All built-in and custom scalars, mapped to their actual values */
export type Scalars = {
  ID: { input: string; output: string; }
  String: { input: string; output: string; }
  Boolean: { input: boolean; output: boolean; }
  Int: { input: number; output: number; }
  Float: { input: number; output: number; }
};

/** The signed-in user, as `GET /api/me` and the GraphQL `me` query return it. */
export type Me = {
  /** Display name, if the provider shared one. */
  displayName: Maybe<Scalars['String']['output']>;
  /** Email, if the provider shared one. */
  email: Maybe<Scalars['String']['output']>;
  /** Role names (`owner`, `admin`, `user`), sorted. */
  roles: Array<Scalars['String']['output']>;
  /** `"<issuer>#<subject>"`: stable across logins. */
  userId: Scalars['String']['output'];
};

export type Mutation = {
  /** Echo a note (the example keeps no state). */
  setNote: Note;
};


export type MutationSetNoteArgs = {
  pinned?: Scalars['Boolean']['input'];
  text: Scalars['String']['input'];
};

/** A note, echoed back by `setNote`. */
export type Note = {
  /** Whether it is pinned. */
  pinned: Scalars['Boolean']['output'];
  /** The note's text. */
  text: Scalars['String']['output'];
};

export type Query = {
  /** The `greeting` flag, read from this request's snapshot. */
  greeting: Scalars['String']['output'];
  /**
   * The signed-in user. `null` when login is off; with login on and no session, `null` plus
   * an `UNAUTHENTICATED` error.
   */
  me: Maybe<Me>;
};

export type Subscription = {
  /** `1..=n`, then complete. */
  ticks: Scalars['Int']['output'];
};


export type SubscriptionTicksArgs = {
  n?: Scalars['Int']['input'];
};
