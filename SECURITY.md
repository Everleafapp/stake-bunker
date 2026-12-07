# Security

**The Stake Bunker is beta software built on a proposal-stage idea (dated 2026-11-30). It has not been audited. It is
not deployed on any public cluster.** Do not lock real stake with it.

## Reporting a vulnerability

Email **leaf@everleaf-app.xyz** with a description and, if you can, a failing test. Please do not open a public issue
for anything that could let someone move locked stake.

## What it guarantees

While a stake account's lockup is in force and its custodian is a bunker, the bunker signs a withdrawal, a withdrawer
change or a lockup change for that account only after an approval signed by an unused one-time key of the bunker's
current tree, once the bunker's delay has passed, if the approval was not cancelled, and only for exactly the stake
account, recipient and amount approved. Withdrawals and withdrawer changes also need the withdrawer's signature, which
the stake program checks.

## What it does not

- **After the lock time.** The stake program stops asking the custodian; the withdrawer key alone suffices again.
- **Off-chain key reuse.** A leaf that signs two different approvals leaks enough to forge. Record a leaf as used
  before releasing a signature.
- **A stolen WOTS secret together with the withdrawer key.** The delay and the cancel path are the only defences.
- **The staker key.** Delegation is outside the lockup: a staker key can deactivate or redelegate.
- **Everything else on Solana.** Validators, vote accounts and fee payers use Ed25519.
- **The bunker program's own upgrade authority.** Deploy it immutable.

## Quantum framing

WOTS+ and Merkle trees rely only on keccak256 preimage and second-preimage resistance; Grover's algorithm reduces that
to about 128 bits. With a bunker in force, no Ed25519 key alone can take the staked SOL. That is the whole claim.
