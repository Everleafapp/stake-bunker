//! The bunker account: a PDA of this program, named as the lockup custodian of the stake accounts it protects.
//! Fixed size (264 bytes), little-endian:
//!
//!   0 discriminator "LEAFBNK1" | 8 version | 9 bump | 10 bunker_id | 42 cluster | 74 root | 106 pub_seed | 138 epoch u32
//!   | 142 next_leaf u32 | 146 next_reserved u32 | 150 delay i64
//!   | 158 pending kind u8 | 159 stake | 191 account (recipient, custodian or withdrawer) | 223 lamports u64
//!   | 231 unix i64 | 239 lockup epoch u64 | 247 flags u8 | 248 ready_at i64 | 256 leaf u32

use leaf_wots::hash::keccak;
use leaf_wots::LEAVES;
use solana_program::program_error::ProgramError;

pub const BUNKER_DISCRIMINATOR: [u8; 8] = *b"LEAFBNK1";
pub const BUNKER_VERSION: u8 = 1;
pub const BUNKER_SIZE: usize = 264;
pub const BUNKER_SEED: &[u8] = b"bunker";
pub const BUNKER_ID_LABEL: &[u8] = b"everleaf/stake-bunker/v1/bunker";

pub const RESERVED: u32 = 16;
pub const RESERVED_START: u32 = LEAVES - RESERVED;
pub const MAX_DELAY_SECONDS: i64 = 365 * 24 * 60 * 60;

/// bunker_id = keccak256(label || cluster || first_root || pub_seed || delay i64): the bunker PDA's seed.
pub fn bunker_id(
    cluster: &[u8; 32],
    first_root: &[u8; 32],
    pub_seed: &[u8; 32],
    delay_seconds: i64,
) -> [u8; 32] {
    keccak(&[
        BUNKER_ID_LABEL,
        cluster,
        first_root,
        pub_seed,
        &delay_seconds.to_le_bytes(),
    ])
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pending {
    /// 0 nothing, else the action tag (1 withdraw, 2 set lockup, 3 authorize withdrawer).
    pub kind: u8,
    pub stake: [u8; 32],
    pub account: [u8; 32],
    pub lamports: u64,
    pub unix: i64,
    pub lockup_epoch: u64,
    pub flags: u8,
    pub ready_at: i64,
    pub leaf: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BunkerState {
    pub bump: u8,
    pub bunker_id: [u8; 32],
    pub cluster: [u8; 32],
    pub root: [u8; 32],
    pub pub_seed: [u8; 32],
    pub epoch: u32,
    pub next_leaf: u32,
    pub next_reserved: u32,
    pub delay_seconds: i64,
    pub pending: Pending,
}

fn a32(d: &[u8], at: usize) -> [u8; 32] {
    d[at..at + 32].try_into().unwrap()
}
fn u32_at(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}
fn u64_at(d: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(d[at..at + 8].try_into().unwrap())
}

impl BunkerState {
    pub fn unpack(d: &[u8]) -> Result<Self, ProgramError> {
        if d.len() != BUNKER_SIZE || d[..8] != BUNKER_DISCRIMINATOR || d[8] != BUNKER_VERSION {
            return Err(ProgramError::InvalidAccountData);
        }
        Ok(BunkerState {
            bump: d[9],
            bunker_id: a32(d, 10),
            cluster: a32(d, 42),
            root: a32(d, 74),
            pub_seed: a32(d, 106),
            epoch: u32_at(d, 138),
            next_leaf: u32_at(d, 142),
            next_reserved: u32_at(d, 146),
            delay_seconds: u64_at(d, 150) as i64,
            pending: Pending {
                kind: d[158],
                stake: a32(d, 159),
                account: a32(d, 191),
                lamports: u64_at(d, 223),
                unix: u64_at(d, 231) as i64,
                lockup_epoch: u64_at(d, 239),
                flags: d[247],
                ready_at: u64_at(d, 248) as i64,
                leaf: u32_at(d, 256),
            },
        })
    }

    pub fn pack(&self, d: &mut [u8]) -> Result<(), ProgramError> {
        if d.len() != BUNKER_SIZE {
            return Err(ProgramError::InvalidAccountData);
        }
        d.fill(0);
        d[..8].copy_from_slice(&BUNKER_DISCRIMINATOR);
        d[8] = BUNKER_VERSION;
        d[9] = self.bump;
        d[10..42].copy_from_slice(&self.bunker_id);
        d[42..74].copy_from_slice(&self.cluster);
        d[74..106].copy_from_slice(&self.root);
        d[106..138].copy_from_slice(&self.pub_seed);
        d[138..142].copy_from_slice(&self.epoch.to_le_bytes());
        d[142..146].copy_from_slice(&self.next_leaf.to_le_bytes());
        d[146..150].copy_from_slice(&self.next_reserved.to_le_bytes());
        d[150..158].copy_from_slice(&self.delay_seconds.to_le_bytes());
        let p = &self.pending;
        d[158] = p.kind;
        d[159..191].copy_from_slice(&p.stake);
        d[191..223].copy_from_slice(&p.account);
        d[223..231].copy_from_slice(&p.lamports.to_le_bytes());
        d[231..239].copy_from_slice(&p.unix.to_le_bytes());
        d[239..247].copy_from_slice(&p.lockup_epoch.to_le_bytes());
        d[247] = p.flags;
        d[248..256].copy_from_slice(&p.ready_at.to_le_bytes());
        d[256..260].copy_from_slice(&p.leaf.to_le_bytes());
        Ok(())
    }

    pub fn clear_pending(&mut self) -> bool {
        let had = self.pending.kind != 0;
        self.pending = Pending::default();
        had
    }

    pub fn rotate(&mut self, new_root: [u8; 32]) {
        self.root = new_root;
        self.epoch += 1;
        self.next_leaf = 0;
        self.next_reserved = RESERVED_START;
        self.clear_pending();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let s = BunkerState {
            bump: 1,
            bunker_id: [2; 32],
            cluster: [3; 32],
            root: [4; 32],
            pub_seed: [5; 32],
            epoch: 6,
            next_leaf: 7,
            next_reserved: RESERVED_START,
            delay_seconds: 3_600,
            pending: Pending {
                kind: 2,
                stake: [8; 32],
                account: [9; 32],
                lamports: 10,
                unix: -11,
                lockup_epoch: 12,
                flags: 7,
                ready_at: 13,
                leaf: 14,
            },
        };
        let mut d = vec![0u8; BUNKER_SIZE];
        s.pack(&mut d).unwrap();
        assert_eq!(BunkerState::unpack(&d).unwrap(), s);
    }
}
