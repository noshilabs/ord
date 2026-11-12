//! NI protocol v0 (docs/PROTOCOL.md in The New Internet) as Rust: ops parsed from inscription bodies, ids, names,
//! paths, pins and site versions, the canonical bytes the wallet inscribes for each op, and each name's host label.
//!
//! This is a port of ni-protocol, the JavaScript reference (`packages/protocol`). It must accept exactly the ops
//! that `parseOp` accepts and encode exactly the bytes `encodeOp` writes: `tests/vectors.rs` runs the reference's
//! own `test/vectors.json`, the cases every implementation must pass. Our ord fork resolves names and sites with
//! this crate, and so does the wallet (ni-core), so the two can't disagree.
//!
//! Parsing never fails loudly: an inscription that is not a valid op is simply not an op (`None`). Building an op
//! returns an [`OpError`], because a bad op there is a bug in the caller, and it must not reach the chain.

mod body;
mod ids;
mod names;
mod op;
mod paths;
mod versions;

pub use {
  body::{decode_body, inscription_op},
  ids::{is_inscription_id, is_ref, resolve_ref},
  names::{HostName, ICANN_TLDS, host_name, normalize_name, site_host, trim_space},
  op::{
    MAX_JSON_DEPTH, MAX_OP_BYTES, MAX_SIGN_CHARS, METAPROTOCOL, Op, OpError, Records, Signers,
    commit_op, encode_op, guestbook_op, name_op, parse_op, ring_op, set_op, sign_op,
  },
  paths::{MAX_PATH_BYTES, MAX_TREE_ENTRIES, content_type_for, normalize_path},
  versions::{Pin, SiteVersion, file_path, list_versions, parse_pin, select_version},
};
