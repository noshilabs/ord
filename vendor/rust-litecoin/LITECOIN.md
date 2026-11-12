# rust-bitcoin for Litecoin

[rust-bitcoin](https://github.com/rust-bitcoin/rust-bitcoin) 0.32.102 with Litecoin's chain parameters. The crate
name and version stay the same, so a `[patch.crates-io]` entry puts it under every crate that depends on `bitcoin`.
Patch all five workspace crates together, or two copies of `bitcoin_hashes` end up in the build:

```toml
[patch.crates-io]
base58ck = { path = "../rust-litecoin/base58" }
bitcoin = { path = "../rust-litecoin/bitcoin" }
bitcoin-io = { path = "../rust-litecoin/io" }
bitcoin-units = { path = "../rust-litecoin/units" }
bitcoin_hashes = { path = "../rust-litecoin/hashes" }
```

`Network::Bitcoin` means Litecoin mainnet, `Network::Testnet` Litecoin's testnet (data directory `testnet4`), and
`Network::Regtest` Litecoin's regtest. Signet and Testnet4 keep Bitcoin's definitions, since Litecoin has neither.

## What changes

- **Genesis**: genesis blocks and chain hashes for mainnet, testnet and regtest.
- **Network magic**: `fbc0b6db` for mainnet and `fdd2c8f1` for testnet.
- **Addresses**:
  - bech32 prefixes `ltc`, `tltc` and `rltc`;
  - base58 prefixes `L` (48), `M` (50), and `Q` (58) on testnet;
  - the old P2SH prefixes (5 and 196) are still decoded.
- **WIF**: 176 on mainnet.
- **Constants**: `SUBSIDY_HALVING_INTERVAL` is 840,000, `TARGET_BLOCK_SPACING` 150 s, `DIFFCHANGE_TIMESPAN` 3.5 days.
- **MWEB**: a transaction with flag 8 or 9 decodes as an integrating transaction (HogEx), i.e. one with an empty
  MWEB body. A non-empty body is an error. Re-encoding drops the flag, and the txid matches either way.
- **Test vectors**: the address vectors are Litecoin-encoded (same payloads). One new fixture is block 3,201,010
  (`tests/data/litecoin_block_….raw`).

## Not changed

- **`consensus::Params`, `Target::MAX_ATTAINABLE_*`, `Amount::MAX_MONEY`**: these keep Bitcoin's values, which
  matters for difficulty and validation helpers.
- **MWEB addresses**: `ltcmweb1…` addresses don't parse.
- **Signed messages**: `sign_message` still uses Bitcoin's prefix.
