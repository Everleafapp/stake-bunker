# Changelog

## 0.1.0 (2026-12-07)

- Bunker program: a stake lockup custodian PDA that signs stake Withdraw, SetLockup and Authorize (withdrawer) by CPI
  only after a WOTS+ approval and a delay; cancel and rotate with reserved leaves; init bound to its parameters.
- `leaf-wots` from Everleafapp/leaf-vault-solana, pinned by commit, under the key domain `everleaf/stake-bunker/v1/`.
- `bunker-tool`: keys, bunker address, init data and signed approvals, offline.
- Client: unsigned lock transactions (new or existing stake) and a read-only check; v1 transaction encoder for the
  local end to end.
- Tests: litesvm with the real stake program; local validator end to end; reproducible build check.
- Design notes crediting the 2026-11-30 bunker mode proposal.
