//! Stake Bunker: a lockup custodian for Solana stake accounts. A stake account whose lockup names a bunker as
//! custodian can, while the lockup is in force, be withdrawn from or have its withdrawer changed only with the
//! withdrawer's signature *and* the bunker's; the bunker gives its signature only for an action signed with a WOTS+
//! one-time key, after a public delay, unless cancelled. Beta, built on a proposal-stage idea (2026-11-30). See
//! docs/DESIGN.md.
#![forbid(unsafe_code)]

pub mod digest;
pub mod error;
pub mod instruction;
pub mod processor;
#[cfg(not(target_os = "solana"))]
pub mod signer;
pub mod stake;
pub mod state;

pub use leaf_wots;

#[cfg(not(feature = "no-entrypoint"))]
mod entrypoint {
    use solana_program::{
        account_info::AccountInfo, entrypoint, entrypoint::ProgramResult, pubkey::Pubkey,
    };

    entrypoint!(process_instruction);

    fn process_instruction(
        program_id: &Pubkey,
        accounts: &[AccountInfo],
        data: &[u8],
    ) -> ProgramResult {
        crate::processor::process(program_id, accounts, data)
    }
}
