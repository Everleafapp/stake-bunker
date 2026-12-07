//! Instruction data and builders. Byte 0 is the instruction number; integers are little-endian.
//!
//!   0 Init     cluster (32) | first_root (32) | pub_seed (32) | delay_seconds i64
//!              accounts: bunker (w), payer (s, w), system program
//!   1 Signed   leaf u32 | expires_at i64 | proof (2,528) | action u8 | payload (digest.rs)
//!              accounts: bunker (w), relayer (s)
//!   2 Execute  -
//!              accounts: bunker (w), stake (w), clock, stake history, stake program, then
//!                withdraw:               recipient (w), withdrawer (s)
//!                set lockup:             -
//!                authorize withdrawer:   current withdrawer (s)

use crate::digest::{
    Action, Signed, ACTION_AUTHORIZE_WITHDRAWER, ACTION_CANCEL, ACTION_ROTATE, ACTION_SET_LOCKUP,
    ACTION_WITHDRAW,
};
use crate::stake::{STAKE_HISTORY, STAKE_PROGRAM};
use leaf_wots::PROOF_BYTES;
use solana_program::{
    instruction::{AccountMeta, Instruction},
    program_error::ProgramError,
    pubkey::Pubkey,
    sysvar,
};
use solana_system_interface::program as system_program;

pub const IX_INIT: u8 = 0;
pub const IX_SIGNED: u8 = 1;
pub const IX_EXECUTE: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BunkerInstruction<'a> {
    Init {
        cluster: [u8; 32],
        first_root: [u8; 32],
        pub_seed: [u8; 32],
        delay_seconds: i64,
    },
    Signed {
        signed: Signed,
        proof: &'a [u8],
        action: Action,
    },
    Execute,
}

struct Reader<'a> {
    d: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ProgramError> {
        if self.d.len() < n {
            return Err(ProgramError::InvalidInstructionData);
        }
        let (a, b) = self.d.split_at(n);
        self.d = b;
        Ok(a)
    }
    fn a32(&mut self) -> Result<[u8; 32], ProgramError> {
        Ok(self.take(32)?.try_into().unwrap())
    }
    fn u8(&mut self) -> Result<u8, ProgramError> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, ProgramError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, ProgramError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64, ProgramError> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}

impl<'a> BunkerInstruction<'a> {
    pub fn unpack(data: &'a [u8]) -> Result<Self, ProgramError> {
        let mut r = Reader { d: data };
        let ix = match r.u8()? {
            IX_INIT => BunkerInstruction::Init {
                cluster: r.a32()?,
                first_root: r.a32()?,
                pub_seed: r.a32()?,
                delay_seconds: r.i64()?,
            },
            IX_SIGNED => {
                let signed = Signed {
                    leaf: r.u32()?,
                    expires_at: r.i64()?,
                };
                let proof = r.take(PROOF_BYTES)?;
                let action = match r.u8()? {
                    ACTION_WITHDRAW => Action::ApproveWithdraw {
                        stake: r.a32()?,
                        recipient: r.a32()?,
                        lamports: r.u64()?,
                    },
                    ACTION_SET_LOCKUP => {
                        let (stake, flags, unix, epoch, custodian) =
                            (r.a32()?, r.u8()?, r.i64()?, r.u64()?, r.a32()?);
                        if flags == 0 || flags > 7 {
                            return Err(ProgramError::InvalidInstructionData);
                        }
                        Action::ApproveSetLockup {
                            stake,
                            flags,
                            unix,
                            epoch,
                            custodian,
                        }
                    }
                    ACTION_AUTHORIZE_WITHDRAWER => Action::ApproveAuthorizeWithdrawer {
                        stake: r.a32()?,
                        new_withdrawer: r.a32()?,
                    },
                    ACTION_CANCEL => Action::Cancel,
                    ACTION_ROTATE => Action::Rotate { new_root: r.a32()? },
                    _ => return Err(ProgramError::InvalidInstructionData),
                };
                BunkerInstruction::Signed {
                    signed,
                    proof,
                    action,
                }
            }
            IX_EXECUTE => BunkerInstruction::Execute,
            _ => return Err(ProgramError::InvalidInstructionData),
        };
        if !r.d.is_empty() {
            return Err(ProgramError::InvalidInstructionData);
        }
        Ok(ix)
    }
}

pub fn init_data(
    cluster: &[u8; 32],
    first_root: &[u8; 32],
    pub_seed: &[u8; 32],
    delay_seconds: i64,
) -> Vec<u8> {
    let mut d = vec![IX_INIT];
    d.extend_from_slice(cluster);
    d.extend_from_slice(first_root);
    d.extend_from_slice(pub_seed);
    d.extend_from_slice(&delay_seconds.to_le_bytes());
    d
}

pub fn signed_data(signed: &Signed, proof: &[u8], action: &Action) -> Vec<u8> {
    let mut d = vec![IX_SIGNED];
    d.extend_from_slice(&signed.leaf.to_le_bytes());
    d.extend_from_slice(&signed.expires_at.to_le_bytes());
    d.extend_from_slice(proof);
    d.push(action.tag());
    d.extend_from_slice(&action.payload());
    d
}

pub fn init(program_id: &Pubkey, bunker: &Pubkey, payer: &Pubkey, data: Vec<u8>) -> Instruction {
    Instruction {
        program_id: *program_id,
        accounts: vec![
            AccountMeta::new(*bunker, false),
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(system_program::ID, false),
        ],
        data,
    }
}

pub fn signed(
    program_id: &Pubkey,
    bunker: &Pubkey,
    relayer: &Pubkey,
    data: Vec<u8>,
) -> Instruction {
    Instruction {
        program_id: *program_id,
        accounts: vec![
            AccountMeta::new(*bunker, false),
            AccountMeta::new_readonly(*relayer, true),
        ],
        data,
    }
}

/// Execute; `extra` are the action's own accounts (see the table above).
pub fn execute(
    program_id: &Pubkey,
    bunker: &Pubkey,
    stake: &Pubkey,
    extra: Vec<AccountMeta>,
) -> Instruction {
    let mut accounts = vec![
        AccountMeta::new(*bunker, false),
        AccountMeta::new(*stake, false),
        AccountMeta::new_readonly(sysvar::clock::ID, false),
        AccountMeta::new_readonly(STAKE_HISTORY, false),
        AccountMeta::new_readonly(STAKE_PROGRAM, false),
    ];
    accounts.extend(extra);
    Instruction {
        program_id: *program_id,
        accounts,
        data: vec![IX_EXECUTE],
    }
}
