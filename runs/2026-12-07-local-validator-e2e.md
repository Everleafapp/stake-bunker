# 2026-12-07: end to end on a local validator, Agave 4.4.2

`SOLANA_BIN=<agave 4.4.2>/bin ./scripts/e2e.sh` after `./scripts/build.sh` (cargo-build-sbf 4.0.0, platform-tools
v1.53). Fresh `solana-test-validator` 4.4.2 ledger with its built-in stake program, the bunker loaded with
`--bpf-program`, feature `B8JJXCy5amZyWG9r7EnUYLwzXSXTxG7GZ1qZ1qggo83g` (SIMD-0500, not active on mainnet when read the
same day) turned off so the validator matches mainnet. Throwaway keys and WOTS secret, deleted at the end. Delay 8 s.

| step | result |
|---|---|
| bunker Init | delay 8 s |
| stake account from the client's **unsigned** create-locked transaction, signed by the test keys | 5 SOL, locked 1 h, custodian = bunker |
| `check` | "guarded by a bunker until the lockup ends" |
| stake Withdraw signed by the withdrawer key alone | refused by the stake program (LockupInForce) |
| ApproveWithdraw 2 SOL, leaf 0 | v1 transaction, 2,830 bytes |
| `check` | the pending withdrawal and its ready time shown |
| Cancel, leaf 1 | v1 transaction, 2,758 bytes |
| Execute | refused, NothingPending |
| ApproveWithdraw 2 SOL, leaf 2 | v1 transaction, 2,830 bytes |
| Execute before the delay | refused, NotReady |
| Cancel with leaf 2 again | refused, LeafUsed |
| Execute after the delay, signed by the withdrawer | stake Withdraw by CPI, bunker signing as custodian: 13,690 CU (including a ComputeBudget instruction) |
| recipient balance | 2 SOL; the would-be thief's address: 0 |

Result: PASS. Nothing was sent to any public cluster.

## Second run: fresh clone

The pre-push check the same day: fresh clone, `cargo fmt --check`, clippy with `-D warnings`, 14 Rust tests, 6 client
tests, the same build hash (`03b8f3da…83e6`) and the same end to end: PASS. Execute used 14,196 CU this time (13,690
in the first run; the steps and sizes were otherwise the same).
