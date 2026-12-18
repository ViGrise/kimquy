//! Censorship-resistant transports for Kimquy.
//!
//! Runs existing pluggable transports (obfs4, Snowflake) as child processes
//! over the pluggable transport protocol. A custom Noise-based Wire protocol
//! is added only if those are blocked. See `docs/design.md`, section 3.
//!
//! Do not implement cryptographic primitives here; compose
//! reviewed crates only. Any custom protocol requires an independent audit
//! before it is recommended to users.
