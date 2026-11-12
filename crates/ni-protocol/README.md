# ni-protocol: NI protocol v0 in Rust

The spec is [docs/PROTOCOL.md](../../docs/PROTOCOL.md). This crate is the Rust port of
[`packages/protocol`](../../packages/protocol), the JavaScript reference: the same rules, checked by the same vectors.
Our ord fork resolves names and sites with it (by path), and the wallet, [`ni-core`](../ni-core), builds its ops with
it, so the two can't disagree. It has no ord dependency: an op comes from an inscription's body, content type, content
encoding and whether it has a delegate.

```rust
let op = ni_protocol::inscription_op(body, "application/json", Some(b"br"), false);
let name = ni_protocol::name_op(" Alice.LTC ")?;
let (bytes, content_type) = (ni_protocol::encode_op(&name)?, name.content_type()); // "alice.ltc", text/plain
```

- **Ids**: `is_inscription_id`, `is_ref` (an id, or `i<n>`: inscription n of the commit's own transaction),
  `resolve_ref`
- **Names**: `normalize_name` (`label.tld`, a TLD ICANN hasn't delegated), `ICANN_TLDS` (IANA's list, pinned in
  `src/icann-tlds.txt`; `packages/protocol/tools/icann.mjs` writes the JavaScript copy from it), `trim_space` (what
  JavaScript's `trim()` strips)
- **Paths**: `normalize_path`, `content_type_for`, `MAX_PATH_BYTES`, `MAX_TREE_ENTRIES`
- **Parsing**: `parse_op` (a `text/plain` body that is one name and nothing else is that name's registration; the
  other ops are JSON, read as PROTOCOL.md requires: UTF-8 without a BOM, 32 levels, no lone surrogates or
  numbers past a double, the last of duplicate keys), `decode_body` (one br stream or one gzip member, nothing after
  it), `inscription_op` (both, and never through a delegate). `Op::to_json` is parseOp's output; `Op::weight`
  sizes caches.
- **Building**: `name_op`, `set_op`, `commit_op`, `ring_op`, and for guestbooks `sign_op` (a visitor's entry, up to
  `MAX_SIGN_CHARS` of plain text) and `guestbook_op` (the owner's rules: `hide`, `Signers`) → a normalized `Op`, or an
  `OpError` in the reference's words; `encode_op` → the bytes `encodeOp` writes, byte for byte (keys in spec order, tree paths sorted, a `set`'s
  records in JavaScript's key order: array indices first, then as written).
- **Versions**: `parse_pin` (`@n`, `?v=n`, `@h<height>`, `?h=<height>`), `list_versions`, `select_version`, `file_path`

## Tests

`tests/vectors.rs` runs [`packages/protocol/test/vectors.json`](../../packages/protocol/test/vectors.json) itself: one
copy, which the JavaScript tests run too (and check that this crate still reads it). Ids, names, paths, content types,
every valid and invalid op (each valid one back through `encode_op`, and the `expectedJson` ones byte for byte),
content encodings, pins, versions and file lookup. Unit tests cover the builders' errors, JavaScript's key order and
string escapes, and `Op::weight`.

```sh
tools/box.sh 'cargo test -p ni-protocol'     # from the monorepo root; builds on the box
```

Result on 2026-10-31: 15 pass (10 vector groups, 5 unit tests); our ord fork's 1,319 tests pass on it. With the
guestbook ops (`sign`, `guestbook`; 44 more vectors), the same day: 16 pass (6 unit tests), and the fork's 45 NI
tests.
