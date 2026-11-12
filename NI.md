# The New Internet in ord

The New Internet keeps names, sites and webrings as inscriptions (its PROTOCOL.md).
With `--index-ni`, this fork also indexes them in tables of its own and serves them at `/r/ni/*`, `/ni/*` and
`/name/*`. Without that flag it is upstream ord 0.29.1 on Litecoin ([LITECOIN.md](LITECOIN.md)): the same routes,
pages and stylesheet, and it opens any index.

## The flag

- `--index-ni` (`ORD_INDEX_NI`, `index_ni` in a config file), off by default, like `--index-runes`.
- It is kept with the index, as ord keeps its other index flags: an index built with it stays an NI index when opened
  without it. NI's record is its own table (`NI_SETTINGS`: the tables' version and the next block), not a new
  `Statistic`, so ord's schema version is unchanged.
- NI reads every block from the index's first, so ord refuses, with an error that says to build a new index:
  - `--index-ni` on an index built without it;
  - an index updated without NI since (by another ord);
  - NI tables of another version.
- `--sites-domain <DOMAIN>` (site hosts: each name's site on its own origin) needs an NI index, and is refused
  without one.

## Upstream files NI touches

Twelve files, about 100 lines. Everything else NI adds is in files of its own.

| File | What | Lines |
|---|---|---|
| `Cargo.toml` | the `ni-protocol` dependency (`crates/ni-protocol`); `vendor` kept out of the workspace | 2 |
| `src/options.rs` | `--index-ni` | 5 |
| `src/settings.rs` | `index_ni`, where every index flag is merged, read and printed; its test | 16 |
| `src/index.rs` | `mod ni`, the `ni` field, and `Ni::open` when the index opens | 9 |
| `src/index/updater.rs` | one call after a block's inscriptions are indexed, when NI is on | 10 |
| `src/subcommand/server.rs` | `mod ni`; `ni::layer` on the router (NI's routes, only with NI; the site hosts, only with `--sites-domain`); `home` and `address` hand their page to `ni::home` and `ni::address`, which add names only with NI; the search box sends a name to `/name/` only with NI; the inscription page's `ni` roles; `--homepage` and `--sites-domain`; the test modules | 50 |
| `src/subcommand/server/server_config.rs` | `homepage` | 1 |
| `src/templates.rs` | `mod ni` and its exports | 4 |
| `src/templates/inscription.rs`, `templates/inscription.html` | the roles block, drawn only when an inscription has a role | 4 |
| `tests/server.rs`, `tests/settings.rs` | the new field in two expected values | 2 |
| `README.md` | the paragraph at its top | 4 |

`--homepage <INSCRIPTION>` serves an inscription's content at `/` (the explorer stays at `/blocks`). It doesn't need
NI, and is off unless set.

`static/index.css` is upstream's file. With NI on, `/static/index.css` answers with it followed by `static/ni.css`
(NI's look and its own classes), from a route NI adds; with NI off it is the file alone.

## NI's own files

| Path | What |
|---|---|
| `crates/ni-protocol/` | the protocol's rules (ops, names, ids, paths, pins, versions), the same crate The New Internet's wallet uses, with the protocol's test vectors |
| `src/index/ni/mod.rs`, `op.rs` | the index: names (the first valid inscription wins), sets, site HEADs, rings, signs, kept by the updater's hook |
| `src/index/ni/browse.rs` | what a browser asks: guestbooks, the feed, webrings, random sites, search, missing pages |
| `src/subcommand/server/ni.rs`, `ni/pages.rs` | `/ni/api/*`, `/ni/<name or root>[@pin]/<path>`, `/r/ni/name\|site\|guestbook/*`, `/name/<name>`, and the 404 pages that say why |
| `src/subcommand/server/ni/hosts.rs` | site hosts (`--sites-domain`) |
| `src/templates/ni.rs`, `templates/name.html`, `ni-home.html`, `ni-address.html`, `ni-roles.html`, `static/ni.css` | the explorer's NI pages and look |
| `src/index/ni/tests.rs`, `src/subcommand/server/tests/ni_*.rs` | tests. Upstream keeps integration tests in `tests/`; these need the server's test harness, so they sit beside it |

NI keeps no state outside the index: no visit counts, no files in the data directory.

## Checking it

```sh
cargo test                                   # ord's own tests, and NI's (lib: index::ni, server::tests::ni_*)
cargo test -p ni-protocol                    # the protocol's vectors
cargo clippy --all-targets -- -D warnings -A clippy::collapsible_match
```

To see the whole delta, compare with the 0.29.1 release: `diff -r <ord-0.29.1> . -x target -x vendor`.
