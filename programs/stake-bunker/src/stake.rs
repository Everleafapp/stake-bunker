//! The stake program instructions the bunker signs as custodian, encoded as the stake program reads them (bincode,
//! u32 tag), and a reader for a stake account's lockup. From solana-program/stake (interface/src/instruction.rs and
//! state.rs), checked 2026-12-07:
//!
//!   Authorize  = 1  (new: Pubkey, StakeAuthorize u32: 0 staker, 1 withdrawer)  accounts: stake w, clock, authority s, [custodian s]
//!   Withdraw   = 4  (lamports u64)        accounts: stake w, recipient w, clock, stake history, withdrawer s, [custodian s]
//!   SetLockup  = 6  (LockupArgs: Option<i64> unix, Option<u64> epoch, Option<Pubkey> custodian)   accounts: stake w, signer s
//!
//! Stake account (StakeStateV2, bincode): u32 tag (1 Initialized, 2 Stake) | rent_exempt_reserve u64 | staker (32) |
//! withdrawer (32) | lockup: unix_timestamp i64 | epoch u64 | custodian (32).

use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey,
    pubkey::Pubkey,
    sysvar,
};

pub const STAKE_PROGRAM: Pubkey = pubkey!("Stake11111111111111111111111111111111111111");
pub const STAKE_HISTORY: Pubkey = pubkey!("SysvarStakeHistory1111111111111111111111111");

pub fn withdraw(
    stake: &Pubkey,
    recipient: &Pubkey,
    withdrawer: &Pubkey,
    custodian: &Pubkey,
    lamports: u64,
) -> Instruction {
    let mut data = 4u32.to_le_bytes().to_vec();
    data.extend_from_slice(&lamports.to_le_bytes());
    Instruction {
        program_id: STAKE_PROGRAM,
        accounts: vec![
            AccountMeta::new(*stake, false),
            AccountMeta::new(*recipient, false),
            AccountMeta::new_readonly(sysvar::clock::ID, false),
            AccountMeta::new_readonly(STAKE_HISTORY, false),
            AccountMeta::new_readonly(*withdrawer, true),
            AccountMeta::new_readonly(*custodian, true),
        ],
        data,
    }
}

pub fn set_lockup(
    stake: &Pubkey,
    custodian: &Pubkey,
    unix: Option<i64>,
    epoch: Option<u64>,
    new_custodian: Option<&Pubkey>,
) -> Instruction {
    let mut data = 6u32.to_le_bytes().to_vec();
    match unix {
        Some(t) => {
            data.push(1);
            data.extend_from_slice(&t.to_le_bytes());
        }
        None => data.push(0),
    }
    match epoch {
        Some(e) => {
            data.push(1);
            data.extend_from_slice(&e.to_le_bytes());
        }
        None => data.push(0),
    }
    match new_custodian {
        Some(c) => {
            data.push(1);
            data.extend_from_slice(c.as_ref());
        }
        None => data.push(0),
    }
    Instruction {
        program_id: STAKE_PROGRAM,
        accounts: vec![
            AccountMeta::new(*stake, false),
            AccountMeta::new_readonly(*custodian, true),
        ],
        data,
    }
}

pub fn authorize_withdrawer(
    stake: &Pubkey,
    withdrawer: &Pubkey,
    custodian: &Pubkey,
    new_withdrawer: &Pubkey,
) -> Instruction {
    let mut data = 1u32.to_le_bytes().to_vec();
    data.extend_from_slice(new_withdrawer.as_ref());
    data.extend_from_slice(&1u32.to_le_bytes());
    Instruction {
        program_id: STAKE_PROGRAM,
        accounts: vec![
            AccountMeta::new(*stake, false),
            AccountMeta::new_readonly(sysvar::clock::ID, false),
            AccountMeta::new_readonly(*withdrawer, true),
            AccountMeta::new_readonly(*custodian, true),
        ],
        data,
    }
}

/// Staker, withdrawer and lockup of an initialised or delegated stake account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meta {
    pub staker: Pubkey,
    pub withdrawer: Pubkey,
    pub lockup_unix: i64,
    pub lockup_epoch: u64,
    pub custodian: Pubkey,
}

pub fn read_meta(d: &[u8]) -> Option<Meta> {
    if d.len() < 124 {
        return None;
    }
    let tag = u32::from_le_bytes(d[0..4].try_into().ok()?);
    if tag != 1 && tag != 2 {
        return None;
    }
    Some(Meta {
        staker: Pubkey::new_from_array(d[12..44].try_into().ok()?),
        withdrawer: Pubkey::new_from_array(d[44..76].try_into().ok()?),
        lockup_unix: i64::from_le_bytes(d[76..84].try_into().ok()?),
        lockup_epoch: u64::from_le_bytes(d[84..92].try_into().ok()?),
        custodian: Pubkey::new_from_array(d[92..124].try_into().ok()?),
    })
}
