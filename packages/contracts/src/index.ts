// @mbround18/contracts: the one TypeScript view of the example service's contract.
// Generated files are written by `make bindings`; never edit them by hand.
export type * from "./generated/schema";
export * from "./generated/graphql";
export * from "./bridge";
export { CONTRACT_SDL_HASH } from "./contract-hash";

// A name in both the GraphQL schema and the ts-rs types resolves to the GraphQL one (the shapes
// are the same type; the ts-rs one is still reachable through "./generated-ts").
export type { Me, Note } from "./generated/schema";
