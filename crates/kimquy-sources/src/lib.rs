//! External sources for Kimquy.
//!
//! Every source other than Kimquy holders is an adapter behind one contract:
//! it reports the length of an original file and returns byte ranges of it.
//! Adapters are untrusted; this crate checks their bytes against the layout
//! record and the ContentID. It holds the HTTP source, offline import and the
//! host for plugin programs that speak the line-based JSON protocol. See
//! `docs/design.md`, section 6, "External sources".
