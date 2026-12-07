//! What a one-time key signs:
//!
//!   keccak256(keccak256("everleaf/stake-bunker/v1") || action u8 || cluster || bunker program || bunker || epoch u32
//!             || leaf u32 || expires_at i64 || payload)                                  integers little-endian
//!
//!   1 ApproveWithdraw              stake (32) | recipient (32) | lamports u64
//!   2 ApproveSetLockup             stake (32) | flags u8 (1 unix, 2 epoch, 4 custodian) | unix i64 | epoch u64 | custodian (32)
//!   3 ApproveAuthorizeWithdrawer   stake (32) | new withdrawer (32)
//!   4 Cancel                       -
//!   5 Rotate                       new_root (32)

use leaf_wots::hash::keccak;

pub const DOMAIN_LABEL: &[u8] = b"everleaf/stake-bunker/v1";

pub const ACTION_WITHDRAW: u8 = 1;
pub const ACTION_SET_LOCKUP: u8 = 2;
pub const ACTION_AUTHORIZE_WITHDRAWER: u8 = 3;
pub const ACTION_CANCEL: u8 = 4;
pub const ACTION_ROTATE: u8 = 5;

pub const LOCKUP_UNIX: u8 = 1;
pub const LOCKUP_EPOCH: u8 = 2;
pub const LOCKUP_CUSTODIAN: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    ApproveWithdraw {
        stake: [u8; 32],
        recipient: [u8; 32],
        lamports: u64,
    },
    ApproveSetLockup {
        stake: [u8; 32],
        flags: u8,
        unix: i64,
        epoch: u64,
        custodian: [u8; 32],
    },
    ApproveAuthorizeWithdrawer {
        stake: [u8; 32],
        new_withdrawer: [u8; 32],
    },
    Cancel,
    Rotate {
        new_root: [u8; 32],
    },
}

impl Action {
    pub fn tag(&self) -> u8 {
        match self {
            Action::ApproveWithdraw { .. } => ACTION_WITHDRAW,
            Action::ApproveSetLockup { .. } => ACTION_SET_LOCKUP,
            Action::ApproveAuthorizeWithdrawer { .. } => ACTION_AUTHORIZE_WITHDRAWER,
            Action::Cancel => ACTION_CANCEL,
            Action::Rotate { .. } => ACTION_ROTATE,
        }
    }

    pub fn is_management(&self) -> bool {
        matches!(self, Action::Cancel | Action::Rotate { .. })
    }

    pub fn payload(&self) -> Vec<u8> {
        let mut p = Vec::with_capacity(81);
        match self {
            Action::ApproveWithdraw {
                stake,
                recipient,
                lamports,
            } => {
                p.extend_from_slice(stake);
                p.extend_from_slice(recipient);
                p.extend_from_slice(&lamports.to_le_bytes());
            }
            Action::ApproveSetLockup {
                stake,
                flags,
                unix,
                epoch,
                custodian,
            } => {
                p.extend_from_slice(stake);
                p.push(*flags);
                p.extend_from_slice(&unix.to_le_bytes());
                p.extend_from_slice(&epoch.to_le_bytes());
                p.extend_from_slice(custodian);
            }
            Action::ApproveAuthorizeWithdrawer {
                stake,
                new_withdrawer,
            } => {
                p.extend_from_slice(stake);
                p.extend_from_slice(new_withdrawer);
            }
            Action::Cancel => {}
            Action::Rotate { new_root } => p.extend_from_slice(new_root),
        }
        p
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signed {
    pub leaf: u32,
    pub expires_at: i64,
}

pub fn digest(
    cluster: &[u8; 32],
    program_id: &[u8; 32],
    bunker: &[u8; 32],
    epoch: u32,
    signed: &Signed,
    action: &Action,
) -> [u8; 32] {
    keccak(&[
        &keccak(&[DOMAIN_LABEL]),
        &[action.tag()],
        cluster,
        program_id,
        bunker,
        &epoch.to_le_bytes(),
        &signed.leaf.to_le_bytes(),
        &signed.expires_at.to_le_bytes(),
        &action.payload(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_change_the_digest() {
        let s = Signed {
            leaf: 1,
            expires_at: 9,
        };
        let a = Action::ApproveWithdraw {
            stake: [1; 32],
            recipient: [2; 32],
            lamports: 5,
        };
        let d = digest(&[0; 32], &[1; 32], &[2; 32], 0, &s, &a);
        assert_ne!(
            d,
            digest(
                &[0; 32],
                &[1; 32],
                &[2; 32],
                0,
                &s,
                &Action::ApproveWithdraw {
                    stake: [1; 32],
                    recipient: [2; 32],
                    lamports: 6
                }
            )
        );
        assert_ne!(d, digest(&[0; 32], &[1; 32], &[3; 32], 0, &s, &a));
        assert_ne!(d, digest(&[0; 32], &[1; 32], &[2; 32], 1, &s, &a));
        assert_ne!(d, digest(&[7; 32], &[1; 32], &[2; 32], 0, &s, &a));
        assert_eq!(
            Action::ApproveSetLockup {
                stake: [0; 32],
                flags: 7,
                unix: 0,
                epoch: 0,
                custodian: [0; 32]
            }
            .payload()
            .len(),
            81
        );
    }
}
