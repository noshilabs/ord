# ord for Litecoin

Official [ord](https://github.com/ordinals/ord) with a short patch queue on top, so the same indexer, explorer, recursive
endpoints and runes run against Litecoin Core. Base: ord 0.29.1. Branch: `litecoin`.

## Running it

Litecoin Core 0.21.x with these settings:

```ini
txindex=1
# Raw blocks and transactions over RPC without MWEB data.
rpcserialversion=1
```

`rpcserialversion=1` is required. Litecoin Core's default (2) adds the MWEB extension block to raw block hex, and ord
can't decode that.

The flags are upstream's, pointed at Litecoin Core. By default ord reads the cookie from `~/.litecoin` and talks to RPC
on port 9332:

```sh
ord --bitcoin-rpc-url http://127.0.0.1:9332 --cookie-file ~/.litecoin/.cookie --index-runes server
```

## Building

The Litecoin chain parameters live in rust-litecoin, a fork of rust-bitcoin 0.32.102 (branch `litecoin`).
`[patch.crates-io]` in `Cargo.toml` swaps it in under every dependency, from `vendor/rust-litecoin`: the crates'
sources, copied from that branch (its own LITECOIN.md is beside them), so a clone of this repository builds alone.
It becomes a git dependency once the branch is published.

## What changes

- **Chain**: rust-litecoin has the genesis blocks, network magic, `ltc`/`tltc`/`rltc` and `L`/`M`/`Q` address
  prefixes, WIF, 840,000-block halvings, 2.5-minute blocks, and HogEx (MWEB) transaction decoding. ord gets
  Litecoin Core's ports and data directories (`testnet4` for testnet).
- **Sats**: supply 8,399,999,990,760,000. A cycle is 3 epochs, because 840,000 % 2016 = 1344.
  - Names run to 12 letters.
  - Degree parsing works for any halving and difficulty interval.
  - Rarity supply is recomputed for Litecoin.
  - Luck uses the scrypt proof-of-work hash.
- **Heights**, kept identical to [ord-litecoin](https://github.com/ynohtna92/ord-litecoin) so inscription numbers and
  rune IDs match ordinalslite.com:
  - first inscription 2,424,429;
  - jubilee 2,608,704;
  - first rune 2,675,600, and UNCOMMON•GOODS mints during the 840,000 blocks after that.
- **Expected block times** use the chain's block spacing.

Tests have Litecoin values: genesis, addresses, sat numbers and names, rune unlock schedule.

## The New Internet

With `--index-ni`, ord also indexes The New Internet's names, sites and webrings and serves them. Without the flag
nothing of it runs. The flag, every upstream file it touches and its own files are in [NI.md](NI.md).

## Not supported

- **`ord wallet`, `ord env`**: these need descriptor wallets and Bitcoin Core. Use a Litecoin wallet instead.
- **SATSCARD**: a Bitcoin card. Its tests are ignored.

## Rebasing onto a new ord release

```sh
git fetch origin --tags
git rebase --onto <new-tag> 0.29.1 litecoin
```

Then run `cargo test --workspace`. New upstream tests with Bitcoin values will fail. Convert them by meaning (an epoch
boundary stays an epoch boundary) rather than by pasting in the new output. Also look for new Bitcoin constants in
the diff: `SUBSIDY_HALVING_INTERVAL *`, `10 * 60`, `bc1`, `[a-z]{1,11}`.
