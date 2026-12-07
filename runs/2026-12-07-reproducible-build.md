# 2026-12-07: two clean builds, same bytes

`./scripts/verify-build.sh`: the bunker built twice, each time in a new empty target folder, from the same commit.

| | |
|---|---|
| cargo-build-sbf | 4.0.0 |
| platform-tools | v1.53 (rustc 1.89.0) |
| leaf-wots | Everleafapp/leaf-vault-solana at f1792e6 (git dependency, Cargo.lock pinned) |
| build 1 `stake_bunker.so` SHA-256 | `03b8f3da0661e3a99956b3997353dfe59f5c9554dbebbf847fe646b5922683e6` |
| build 2 `stake_bunker.so` SHA-256 | `03b8f3da0661e3a99956b3997353dfe59f5c9554dbebbf847fe646b5922683e6` |
| result | identical |

Deterministic on one machine and toolchain. Another platform-tools version gives other bytes; a pinned container build
(for example `solana-verify build`) for cross-machine checks is not done yet.
