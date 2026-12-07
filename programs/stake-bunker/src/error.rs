//! Program errors, returned as `ProgramError::Custom(code)`. Codes are stable.

use solana_program::program_error::ProgramError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum BunkerError {
    /// The bunker account is not this program's bunker PDA for its stored id, or not initialised.
    InvalidBunker = 0,
    /// Init: the bunker already exists.
    AlreadyInitialized = 1,
    /// A root must not be zero.
    ZeroRoot = 2,
    /// The signed action's expiry has passed.
    Expired = 3,
    /// The leaf index is 4096 or more.
    LeafOutOfRange = 4,
    /// The leaf is below its region's counter: already used or skipped.
    LeafUsed = 5,
    /// The signature does not recover the stored root for this digest.
    BadSignature = 6,
    /// A reserved leaf (4080..4095) signed something other than Cancel or Rotate.
    ReservedLeafAction = 7,
    /// Execute or Cancel with nothing pending.
    NothingPending = 8,
    /// Execute before the delay has passed.
    NotReady = 9,
    /// An account does not match the pending action.
    PendingMismatch = 10,
    /// Init: the delay is negative or above the maximum.
    InvalidDelay = 11,
    /// The stake program account is not the stake program.
    InvalidStakeProgram = 12,
}

impl From<BunkerError> for ProgramError {
    fn from(e: BunkerError) -> Self {
        ProgramError::Custom(e as u32)
    }
}
