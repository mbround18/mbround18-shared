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
};

export type Subscription = {
  /** `1..=n`, then complete. */
  ticks: Scalars['Int']['output'];
};


export type SubscriptionTicksArgs = {
  n?: Scalars['Int']['input'];
};
