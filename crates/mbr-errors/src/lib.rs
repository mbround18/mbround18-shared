//! One error type for HTTP APIs: [`ApiError`] renders to a stable JSON body in either the
//! simple shape (`{"error","code","requestId"}`) or RFC 9457 problem details, logs itself once
//! with its request id, and converts from the usual integration errors without leaking internals.
#![forbid(unsafe_code)]
