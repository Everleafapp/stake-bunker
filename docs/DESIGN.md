# Stake Bunker: design

Status: **beta, built on a proposal-stage idea (dated 2026-11-30)**. Not audited. Local validators only.

## 1. The idea and where it comes from

On 2026-11-30 Anatoly Yakovenko described a "boring pqc bunker mode" for staked SOL: make a post-quantum-protected
signer the **lockup custodian** of a stake account and keep the withdrawer key offline
([crypto.news, 2026-11-30](https://crypto.news/solana-post-quantum-bunker-mode-staked-sol/)). It was a proposal, not
a tool. This repository is one independent way to build it. It is not affiliated with or endorsed by him, Anza, the
Solana Foundation or anyone else.

## 2. What the stake program already gives us

Read in the stake program's source ([solana-program/stake](https://github.com/solana-program/stake), interface and
program crates) on 2026-12-07, and exercised in `programs/stake-bunker/tests/bunker.rs` against the Core BPF stake
program that litesvm 0.13.1 bundles:

| operation | while the lockup is in force | after it ends |
|---|---|---|
| Withdraw | withdrawer **and** custodian | withdrawer |
| Authorize a new withdrawer | withdrawer **and** custodian | withdrawer |
| SetLockup (change time, epoch or custodian) | custodian **alone** | withdrawer |
| Authorize a new staker, delegate, deactivate | staker (lockup does not apply) | staker |

A lockup is in force while its unix time or its epoch is in the future. A custodian that does not sign counts as
missing.

So if the custodian is a program that only signs under its own rules, the withdrawer key alone cannot move the SOL,
however it was obtained, until the lockup ends.

## 3. What the bunker adds

A bunker is a PDA of this program. It is named as the custodian of one or more stake accounts and signs a stake
instruction as custodian (by CPI, with its PDA seeds) only when:

1. an **approval** was signed with an unused **WOTS+ one-time key** of the bunker's tree (keccak256, w = 16,
   4,096 keys; the `leaf-wots` crate from
   [Everleafapp/leaf-vault-solana](https://github.com/Everleafapp/leaf-vault-solana), pinned by commit, under the key
   domain `everleaf/stake-bunker/v1/`);
2. the bunker's **delay** has passed since the approval was recorded (fixed at creation, at most one year);
3. the approval was not **cancelled** in the meantime;
4. the stake account, and for withdrawals the recipient, match the approval exactly.

| approval | what Execute does | who must also sign Execute |
|---|---|---|
| ApproveWithdraw (stake, recipient, lamports) | stake `Withdraw` with the bunker as custodian | the withdrawer |
| ApproveSetLockup (stake, new time / epoch / custodian) | stake `SetLockup` signed by the bunker | nobody (anyone may submit) |
| ApproveAuthorizeWithdrawer (stake, new withdrawer) | stake `Authorize` (withdrawer) with the bunker as custodian | the current withdrawer |

Cancel and Rotate (move to a new tree, epoch + 1) are signed actions too. Leaves 4080 to 4095 are reserved for them,
so a bunker whose ordinary leaves are used up can still cancel and rotate.

One approval is pending per bunker at a time; a new approval replaces the old one. Anyone may submit a signed
approval (the relayer pays the fee and gains nothing); the signature binds the cluster, program, bunker, tree epoch,
leaf, expiry and the full action.

## 4. Who can do what

| attacker holds | can they move the SOL while locked? |
|---|---|
| the withdrawer key (stolen, or derived from its public key by a future quantum computer) | **No.** Withdraw and Authorize need the bunker; SetLockup needs the bunker. |
| the WOTS secret only | **No.** They can approve, but Withdraw and Authorize still need the withdrawer key. They can approve a SetLockup that moves the custodian to themselves; after the delay that leaves the withdrawer key as the only lock, which is the situation without a bunker. Cancel it during the delay. |
| both | Yes, after the delay, unless the owner cancels first. |
| the staker key | Can deactivate or redelegate, which costs rewards but does not move SOL out. Split and merge carry the lockup and custodian over in the stake program's source; that is not tested here. |

This is the bunker's claim: **with a bunker in force, no Ed25519 key alone can take the staked SOL.** It is not a
claim about Solana as a whole; validators, vote accounts and the fee payer all use Ed25519.

## 5. Limits the owner must manage

- **The lockup ends.** When the lock time passes, the withdrawer key alone controls the account again
  (`protection_ends_when_the_lockup_expires` in the tests). Renewing needs an ApproveSetLockup, which waits for the
  delay: start a renewal at least one delay before the lock time. A rolling lock of weeks to months is the intended use.
- **Losing the WOTS secret** locks the SOL until the lock time. Choose the lock length with that in mind; keep the seed
  backed up offline.
- **One leaf, one signature.** A leaf that signs two different approvals leaks enough to forge a third. The program
  refuses a used leaf; it cannot see a signature that was never submitted. `bunker-tool` does not track leaves.
- **Watch the bunker.** A pending approval is public during the delay (`stake-bunker check` shows it). If it is not
  yours, cancel it with any unused leaf and rotate.
- **The bunker program itself** must be deployed immutable, or its upgrade authority is the weak point.
- Stake pools and liquid staking tokens are out of scope: their stake accounts belong to the pool.

## 6. Accounts and encoding

The bunker account is 264 bytes (`programs/stake-bunker/src/state.rs` lists every offset). Its address is
`PDA(["bunker", bunker_id])` with `bunker_id = keccak256("everleaf/stake-bunker/v1/bunker" || cluster || first root ||
public seed || delay)`, so nobody can create a bunker at your address with other parameters.

Signed digest (`digest.rs`):

    keccak256(keccak256("everleaf/stake-bunker/v1") || action || cluster || program || bunker || epoch
              || leaf || expires_at || payload)

Instructions (`instruction.rs`): 0 Init, 1 Signed (leaf, expiry, 2,528-byte proof, action), 2 Execute. A Signed
instruction carries 2,614 bytes of data for a withdrawal approval, more than a legacy transaction's 1,232 bytes, so it is
sent as a v1 transaction (SIMD-0385, up to 4,096 bytes): 2,830 bytes in the recorded run in `runs/`.

## 7. Putting a stake account under a bunker

- **New stake:** create the stake account and Initialize it with the bunker as custodian in one transaction
  (`stake-bunker create-locked`), then delegate as usual.
- **Existing stake without a lockup:** one SetLockup signed by the withdrawer, setting the lock time and the bunker as
  custodian (`stake-bunker lock-existing`).

The client prints these **unsigned**; the owner reviews and signs them in their own wallet. It never takes a key.

## 8. Testing

- Unit tests: state round trip, digest field binding.
- litesvm (`tests/bunker.rs`, 12 tests): real stake accounts, the lockup holding against the withdrawer key alone,
  withdraw after the delay, refusals before it, mismatched stake / recipient / program, cancel with ordinary and
  reserved leaves, leaf reuse and range, tampered / foreign / expired signatures, ending the lockup early, changing the
  withdrawer, expiry, rotation, init binding.
- Local validator (`scripts/e2e.sh`): the same flow end to end on `solana-test-validator`, recorded in `runs/`.
