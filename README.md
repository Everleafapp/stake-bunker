# Stake Bunker

Lock staked SOL behind a hash-based one-time key with a delay. Unsigned transactions only.

A stake account's **lockup custodian** must co-sign every withdrawal and every change of withdrawer while the lockup
is in force. The Stake Bunker is a Solana program that acts as that custodian and signs only for an action approved
with a **WOTS+ one-time signature**, after a **public delay**, unless it is **cancelled**. A thief, or a future quantum
computer, that gets the withdrawer key still cannot move the SOL; they would also need the one-time key, and the owner
can see and cancel the attempt during the delay.

> **Beta, built on a proposal-stage idea (dated 2026-11-30). Not audited. Local validators only, not deployed on any
> public cluster.** Do not lock real stake with it. See [SECURITY.md](SECURITY.md).

## Where the idea comes from

On 2026-11-30 Anatoly Yakovenko proposed a "boring pqc bunker mode" for staked SOL: a post-quantum signer as the stake
account's lockup custodian, the withdrawer key kept offline
([crypto.news, 2026-11-30](https://crypto.news/solana-post-quantum-bunker-mode-staked-sol/)). This is an independent
build of that idea, not affiliated with or endorsed by him or anyone else.

## Who it is for

People who hold staked SOL for the long term and want a second, hash-based lock on it, and developers who want to try
the bunker idea on a local validator before anything like it exists on mainnet.

## How it works

| step | who | what |
|---|---|---|
| Init | owner | create the bunker PDA (tree root, public seed, delay) |
| Lock | owner, in their own wallet | stake account custodian = bunker, lock time set (client prints the unsigned transaction) |
| Approve | owner signs offline, anyone submits | ApproveWithdraw / ApproveSetLockup / ApproveAuthorizeWithdrawer; starts the delay |
| Watch | anyone | `stake-bunker check`: lockup, custodian, pending approval and when it is ready |
| Cancel | owner (any unused one-time key) | clears the pending approval |
| Execute | after the delay; the withdrawer signs withdrawals and withdrawer changes | the bunker signs the stake instruction as custodian |

What the stake program enforces, who can do what with which key, and the limits: [docs/DESIGN.md](docs/DESIGN.md).

The most important limit: **protection ends when the lock time passes.** Renew it (an ApproveSetLockup, which waits for
the delay) at least one delay before then.

## Measured (local validator, 2026-12-07)

| | |
|---|---|
| Signed approval (withdraw) | one 2,830-byte v1 transaction (SIMD-0385) |
| Execute (stake Withdraw by CPI, bunker as custodian) | 13,690 and 14,196 CU in two runs |
| Withdrawer key alone, lockup in force | refused by the stake program |
| End to end: lock, refuse, approve, cancel, refusals, withdraw | PASS, [runs/2026-12-07-local-validator-e2e.md](runs/2026-12-07-local-validator-e2e.md) |
| Two clean builds | same SHA-256, [runs/2026-12-07-reproducible-build.md](runs/2026-12-07-reproducible-build.md) |

## Quick start

Requires Rust 1.95 (pinned), the Solana CLI (Agave 4.x for v1 transactions; tested with 4.4.2; the program builds with
cargo-build-sbf 4.0.0) and Node 20.19 or later.

```sh
./scripts/build.sh                        # target/deploy/stake_bunker.so
cargo test                                # unit tests + litesvm tests with the real stake program
(cd client && npm ci && npm test)         # client: encodings, unsigned transactions, read-only check
./scripts/e2e.sh                          # local validator end to end (SOLANA_BIN=<agave>/bin if not on PATH)
./scripts/verify-build.sh                 # two clean builds, same hash
```

The client never takes a key. It prints transactions unsigned, as base64, for your wallet to review and sign:

```sh
node client/src/cli.mjs check         --rpc <url> --program <bunker program> --stake <stake account>
node client/src/cli.mjs lock-existing --rpc <url> --stake <stake> --withdrawer <withdrawer> --bunker <bunker> --until 2027-03-01
node client/src/cli.mjs create-locked --rpc <url> --payer <payer> --stake <new stake> --staker <staker> \
  --withdrawer <withdrawer> --bunker <bunker> --until 2027-03-01 --sol 10
```

`tools/bunker-tool` makes the one-time keys and signed approvals offline:

```sh
cargo run --release -p bunker-tool -- keys    --seed-file my.seed           # root and public seed
cargo run --release -p bunker-tool -- address --program <id> --cluster <genesis hex> --root <hex> --pub-seed <hex> --delay 604800
cargo run --release -p bunker-tool -- sign    --seed-file my.seed --epoch 0 --leaf 0 --expires <unix> \
  --program <id> --bunker <bunker> --cluster <genesis hex> --action withdraw --stake <s> --recipient <r> --lamports <n>
```

It does not track used leaves: never sign two different approvals with one leaf.

## Status and limits

- Not deployed anywhere public. A devnet deployment needs devnet SOL from a faucet that requires a person.
- Tested against the Core BPF stake program bundled with litesvm 0.13.1 and the one in Agave 4.4.2's test validator.
- No wallet supports it; signing approvals needs `bunker-tool` or your own code.
- The bunker program must be deployed immutable, or its upgrade authority becomes the weak point.

## License

MIT. See [LICENSE](LICENSE).
