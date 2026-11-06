// Not part of the public API: lets @mbround18/auth-client reach the 006 GET/PATCH/DELETE routes
// through the same hardened transport. Callers of @mbround18/api-client get POST only.
export { transport } from "./request";
export type { TransportMethod } from "./request";
