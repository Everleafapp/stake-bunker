//! Program tests on litesvm with the built program (`scripts/build.sh` first) and the stake program litesvm ships
//! (the Core BPF stake program). Every stake account here is real: created, initialised with a lockup whose custodian
//! is the bunker, and then withdrawn from or changed only through the stake program.
#![allow(clippy::result_large_err)]

use std::sync::OnceLock;

use litesvm::types::{FailedTransactionMetadata, TransactionMetadata};
use litesvm::LiteSVM;
use solana_address::Address;
use solana_instruction::{error::InstructionError, AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction::Transaction;
use solana_transaction_error::TransactionError;
use stake_bunker::digest::{digest, Action, Signed, LOCKUP_CUSTODIAN, LOCKUP_UNIX};
use stake_bunker::error::BunkerError;
use stake_bunker::instruction;
use stake_bunker::signer::{pub_seed_of, tree_key, Tree};
use stake_bunker::stake::{self, read_meta, STAKE_PROGRAM};
use stake_bunker::state::{bunker_id, BunkerState, BUNKER_SEED, RESERVED_START};

const CLUSTER: [u8; 32] = [0xc1; 32];
const NOW: i64 = 1_800_000_000;
const DELAY: i64 = 7 * 86_400;
const LOCK_UNTIL: i64 = NOW + 365 * 86_400;
const SEED: [u8; 32] = [0x5b; 32];
const SOL: u64 = 1_000_000_000;
const STAKE_SIZE: usize = 200;

/// StakeError codes of the stake program (interface/src/error.rs).
const STAKE_LOCKUP_IN_FORCE: u32 = 1;
/// The core BPF stake program counts a custodian that did not sign as missing.
const STAKE_CUSTODIAN_MISSING: u32 = 7;

fn program_so() -> &'static [u8] {
    static B: OnceLock<Vec<u8>> = OnceLock::new();
    B.get_or_init(|| {
        let p = format!(
            "{}/../../target/deploy/stake_bunker.so",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(&p).unwrap_or_else(|e| panic!("read {p}: {e} (run scripts/build.sh first)"))
    })
}

fn tree(epoch: u32) -> &'static Tree {
    static T0: OnceLock<Tree> = OnceLock::new();
    static T1: OnceLock<Tree> = OnceLock::new();
    match epoch {
        0 => T0.get_or_init(|| tree_key(SEED, 0).build()),
        _ => T1.get_or_init(|| tree_key(SEED, 1).build()),
    }
}

struct Env {
    svm: LiteSVM,
    program: Address,
    bunker: Address,
    payer: Keypair,
    withdrawer: Keypair,
    stake: Address,
}

impl Env {
    /// The bunker initialised, and a 10 SOL stake account locked until LOCK_UNTIL with the bunker as custodian.
    fn new() -> Self {
        let mut svm = LiteSVM::new();
        let program = Address::new_unique();
        svm.add_program(program, program_so()).unwrap();
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 1_000 * SOL).unwrap();
        let id = bunker_id(&CLUSTER, &tree(0).root(), &pub_seed_of(&SEED), DELAY);
        let bunker = Address::find_program_address(&[BUNKER_SEED, &id], &program).0;
        let mut env = Env {
            svm,
            program,
            bunker,
            payer,
            withdrawer: Keypair::new(),
            stake: Address::default(),
        };
        env.set_time(NOW);
        let ix = instruction::init(
            &program,
            &bunker,
            &env.payer.pubkey(),
            instruction::init_data(&CLUSTER, &tree(0).root(), &pub_seed_of(&SEED), DELAY),
        );
        env.send(&[ix]).unwrap();
        env.stake = env.new_stake(10 * SOL, LOCK_UNTIL, &bunker.clone());
        env
    }

    /// Create and initialise a stake account through the stake program (Initialize = 0: Authorized, Lockup).
    fn new_stake(&mut self, lamports: u64, lock_until: i64, custodian: &Address) -> Address {
        let k = Keypair::new();
        let rent = self.svm.minimum_balance_for_rent_exemption(STAKE_SIZE);
        let create = solana_system_interface::instruction::create_account(
            &self.payer.pubkey(),
            &k.pubkey(),
            rent + lamports,
            STAKE_SIZE as u64,
            &STAKE_PROGRAM,
        );
        let mut data = 0u32.to_le_bytes().to_vec();
        data.extend_from_slice(self.payer.pubkey().as_ref()); // staker
        data.extend_from_slice(self.withdrawer.pubkey().as_ref()); // withdrawer
        data.extend_from_slice(&lock_until.to_le_bytes());
        data.extend_from_slice(&0u64.to_le_bytes());
        data.extend_from_slice(custodian.as_ref());
        let init = Instruction {
            program_id: STAKE_PROGRAM,
            accounts: vec![
                AccountMeta::new(k.pubkey(), false),
                AccountMeta::new_readonly(solana_program::sysvar::rent::ID, false),
            ],
            data,
        };
        self.send_with(&[create, init], &[&k]).unwrap();
        k.pubkey()
    }

    fn set_time(&mut self, t: i64) {
        let mut c: solana_clock::Clock = self.svm.get_sysvar();
        c.unix_timestamp = t;
        self.svm.set_sysvar(&c);
    }

    fn advance(&mut self, secs: i64) {
        let mut c: solana_clock::Clock = self.svm.get_sysvar();
        c.unix_timestamp += secs;
        let slot = c.slot + 10;
        self.svm.warp_to_slot(slot);
        c.slot = slot;
        self.svm.set_sysvar(&c);
    }

    fn state(&self) -> BunkerState {
        BunkerState::unpack(&self.svm.get_account(&self.bunker).unwrap().data).unwrap()
    }

    fn lamports(&self, a: &Address) -> u64 {
        self.svm.get_account(a).map(|a| a.lamports).unwrap_or(0)
    }

    fn signed_ix(&self, leaf: u32, action: Action) -> Instruction {
        self.signed_ix_epoch(leaf, action, self.state().epoch, NOW + 30 * 86_400)
    }

    fn signed_ix_epoch(
        &self,
        leaf: u32,
        action: Action,
        epoch: u32,
        expires_at: i64,
    ) -> Instruction {
        let signed = Signed { leaf, expires_at };
        let d = digest(
            &CLUSTER,
            &self.program.to_bytes(),
            &self.bunker.to_bytes(),
            self.state().epoch,
            &signed,
            &action,
        );
        let proof = tree(epoch).prove(leaf, &d);
        instruction::signed(
            &self.program,
            &self.bunker,
            &self.payer.pubkey(),
            instruction::signed_data(&signed, &proof, &action),
        )
    }

    fn approve_withdraw(&self, leaf: u32, recipient: &Address, lamports: u64) -> Instruction {
        self.signed_ix(
            leaf,
            Action::ApproveWithdraw {
                stake: self.stake.to_bytes(),
                recipient: recipient.to_bytes(),
                lamports,
            },
        )
    }

    fn execute_withdraw(&self, recipient: &Address) -> Instruction {
        instruction::execute(
            &self.program,
            &self.bunker,
            &self.stake,
            vec![
                AccountMeta::new(*recipient, false),
                AccountMeta::new_readonly(self.withdrawer.pubkey(), true),
            ],
        )
    }

    fn send(
        &mut self,
        ixs: &[Instruction],
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        self.send_with(ixs, &[])
    }

    fn send_with(
        &mut self,
        ixs: &[Instruction],
        extra: &[&Keypair],
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        let mut signers: Vec<&Keypair> = vec![&self.payer];
        signers.extend_from_slice(extra);
        let tx = Transaction::new_signed_with_payer(
            ixs,
            Some(&self.payer.pubkey()),
            &signers,
            self.svm.latest_blockhash(),
        );
        let r = self.svm.send_transaction(tx);
        self.svm.expire_blockhash();
        r
    }

    fn as_withdrawer(
        &mut self,
        ixs: &[Instruction],
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        let w = self.withdrawer.insecure_clone();
        self.send_with(ixs, &[&w])
    }
}

fn custom(r: Result<TransactionMetadata, FailedTransactionMetadata>) -> u32 {
    match r {
        Err(f) => match f.err {
            TransactionError::InstructionError(_, InstructionError::Custom(c)) => c,
            e => panic!("expected a custom error, got {e:?}\n{:?}", f.meta.logs),
        },
        Ok(_) => panic!("expected failure"),
    }
}

fn err(e: BunkerError) -> u32 {
    e as u32
}

#[test]
fn the_lockup_holds_without_the_bunker() {
    let mut env = Env::new();
    let thief = Address::new_unique();
    // The withdrawer key alone cannot withdraw while the lockup is in force ...
    let ix = Instruction {
        program_id: STAKE_PROGRAM,
        accounts: stake::withdraw(
            &env.stake,
            &thief,
            &env.withdrawer.pubkey(),
            &env.bunker,
            SOL,
        )
        .accounts[..5]
            .to_vec(),
        data: stake::withdraw(
            &env.stake,
            &thief,
            &env.withdrawer.pubkey(),
            &env.bunker,
            SOL,
        )
        .data,
    };
    assert_eq!(custom(env.as_withdrawer(&[ix])), STAKE_LOCKUP_IN_FORCE);
    // ... nor hand the stake to a new withdrawer ...
    let mut ix =
        stake::authorize_withdrawer(&env.stake, &env.withdrawer.pubkey(), &env.bunker, &thief);
    ix.accounts[3].is_signer = false;
    assert_eq!(custom(env.as_withdrawer(&[ix])), STAKE_CUSTODIAN_MISSING);
    // ... nor end the lockup or replace the custodian.
    let ix = stake::set_lockup(
        &env.stake,
        &env.withdrawer.pubkey(),
        Some(0),
        None,
        Some(&thief),
    );
    assert!(env.as_withdrawer(&[ix]).is_err());
    assert_eq!(env.lamports(&thief), 0);
    assert_eq!(
        read_meta(&env.svm.get_account(&env.stake).unwrap().data)
            .unwrap()
            .custodian,
        env.bunker
    );
}

#[test]
fn withdraw_after_the_delay() {
    let mut env = Env::new();
    let to = Address::new_unique();
    let ix = env.approve_withdraw(0, &to, 3 * SOL);
    env.send(&[ix]).unwrap();
    let s = env.state();
    assert_eq!(s.pending.kind, 1);
    assert_eq!(s.pending.ready_at, NOW + DELAY);
    assert_eq!(s.next_leaf, 1);

    let ix = env.execute_withdraw(&to);
    assert_eq!(custom(env.as_withdrawer(&[ix])), err(BunkerError::NotReady));
    env.advance(DELAY);
    let ix = env.execute_withdraw(&to);
    env.as_withdrawer(&[ix]).unwrap();
    assert_eq!(env.lamports(&to), 3 * SOL);
    assert_eq!(env.state().pending.kind, 0);
    // One approval, one execution.
    let ix = env.execute_withdraw(&to);
    assert_eq!(
        custom(env.as_withdrawer(&[ix])),
        err(BunkerError::NothingPending)
    );
}

#[test]
fn execute_still_needs_the_withdrawer() {
    let mut env = Env::new();
    let to = Address::new_unique();
    let ix = env.approve_withdraw(0, &to, SOL);
    env.send(&[ix]).unwrap();
    env.advance(DELAY);
    // Someone else's key in the withdrawer slot: the stake program refuses.
    let other = Keypair::new();
    let ix = instruction::execute(
        &env.program,
        &env.bunker,
        &env.stake,
        vec![
            AccountMeta::new(to, false),
            AccountMeta::new_readonly(other.pubkey(), true),
        ],
    );
    assert!(env.send_with(&[ix], &[&other]).is_err());
    assert_eq!(env.lamports(&to), 0);
}

#[test]
fn execute_must_match_the_approval() {
    let mut env = Env::new();
    let to = Address::new_unique();
    let ix = env.approve_withdraw(0, &to, SOL);
    env.send(&[ix]).unwrap();
    env.advance(DELAY);
    let elsewhere = Address::new_unique();
    let ix = env.execute_withdraw(&elsewhere);
    assert_eq!(
        custom(env.as_withdrawer(&[ix])),
        err(BunkerError::PendingMismatch)
    );
    // A different stake account with the same custodian.
    let other = env.new_stake(SOL, LOCK_UNTIL, &env.bunker.clone());
    let ix = instruction::execute(
        &env.program,
        &env.bunker,
        &other,
        vec![
            AccountMeta::new(to, false),
            AccountMeta::new_readonly(env.withdrawer.pubkey(), true),
        ],
    );
    assert_eq!(
        custom(env.as_withdrawer(&[ix])),
        err(BunkerError::PendingMismatch)
    );
    let ix = instruction::execute(
        &env.program,
        &env.bunker,
        &env.stake,
        vec![
            AccountMeta::new(to, false),
            AccountMeta::new_readonly(env.withdrawer.pubkey(), true),
        ],
    );
    let mut wrong = ix.clone();
    wrong.accounts[4] = AccountMeta::new_readonly(Address::new_unique(), false);
    assert_eq!(
        custom(env.as_withdrawer(&[wrong])),
        err(BunkerError::InvalidStakeProgram)
    );
    env.as_withdrawer(&[ix]).unwrap();
    assert_eq!(env.lamports(&to), SOL);
}

#[test]
fn cancel_with_the_next_leaf_or_a_reserved_leaf() {
    let mut env = Env::new();
    let to = Address::new_unique();
    let ix = env.approve_withdraw(0, &to, SOL);
    env.send(&[ix]).unwrap();
    let ix = env.signed_ix(1, Action::Cancel);
    env.send(&[ix]).unwrap();
    assert_eq!(env.state().pending.kind, 0);
    env.advance(DELAY);
    let ix = env.execute_withdraw(&to);
    assert_eq!(
        custom(env.as_withdrawer(&[ix])),
        err(BunkerError::NothingPending)
    );

    // A thief who holds the withdrawer key cannot propose anything; the owner's reserved leaf cancels the owner's own
    // mistaken approval too.
    let ix = env.approve_withdraw(2, &to, SOL);
    env.send(&[ix]).unwrap();
    let ix = env.signed_ix(RESERVED_START, Action::Cancel);
    env.send(&[ix]).unwrap();
    assert_eq!(env.state().next_reserved, RESERVED_START + 1);
    let ix = env.signed_ix(RESERVED_START + 1, Action::Cancel);
    assert_eq!(custom(env.send(&[ix])), err(BunkerError::NothingPending));
}

#[test]
fn one_time_keys_are_one_time() {
    let mut env = Env::new();
    let to = Address::new_unique();
    let ix = env.approve_withdraw(5, &to, SOL);
    env.send(&[ix]).unwrap();
    // Leaves below the counter are spent, including the skipped ones.
    for leaf in [0, 4, 5] {
        let ix = env.approve_withdraw(leaf, &to, SOL);
        assert_eq!(custom(env.send(&[ix])), err(BunkerError::LeafUsed));
    }
    // Leaf 4096 does not exist; the signer refuses it, so write the index into a valid instruction by hand.
    let mut ix = env.signed_ix(6, Action::Cancel);
    ix.data[1..5].copy_from_slice(&4096u32.to_le_bytes());
    assert_eq!(custom(env.send(&[ix])), err(BunkerError::LeafOutOfRange));
    let ix = env.approve_withdraw(RESERVED_START, &to, SOL);
    assert_eq!(
        custom(env.send(&[ix])),
        err(BunkerError::ReservedLeafAction)
    );
}

#[test]
fn forged_tampered_and_expired_signatures_fail() {
    let mut env = Env::new();
    let to = Address::new_unique();
    // Signed for one amount, sent with another.
    let mut ix = env.approve_withdraw(0, &to, SOL);
    let n = ix.data.len();
    ix.data[n - 8..].copy_from_slice(&(9 * SOL).to_le_bytes());
    assert_eq!(custom(env.send(&[ix])), err(BunkerError::BadSignature));
    // A flipped proof byte.
    let mut ix = env.approve_withdraw(0, &to, SOL);
    ix.data[20] ^= 1;
    assert_eq!(custom(env.send(&[ix])), err(BunkerError::BadSignature));
    // Signed by another seed's tree.
    let other = tree_key([0x77; 32], 0).build();
    let action = Action::ApproveWithdraw {
        stake: env.stake.to_bytes(),
        recipient: to.to_bytes(),
        lamports: SOL,
    };
    let signed = Signed {
        leaf: 0,
        expires_at: NOW + 86_400,
    };
    let d = digest(
        &CLUSTER,
        &env.program.to_bytes(),
        &env.bunker.to_bytes(),
        0,
        &signed,
        &action,
    );
    let ix = instruction::signed(
        &env.program,
        &env.bunker,
        &env.payer.pubkey(),
        instruction::signed_data(&signed, &other.prove(0, &d), &action),
    );
    assert_eq!(custom(env.send(&[ix])), err(BunkerError::BadSignature));
    // Expired.
    let ix = env.signed_ix_epoch(0, action, 0, NOW - 1);
    assert_eq!(custom(env.send(&[ix])), err(BunkerError::Expired));
    assert_eq!(env.state().next_leaf, 0);
}

#[test]
fn end_the_lockup_early_or_move_it_to_a_new_bunker() {
    let mut env = Env::new();
    let new_custodian = Address::new_unique();
    let action = Action::ApproveSetLockup {
        stake: env.stake.to_bytes(),
        flags: LOCKUP_UNIX | LOCKUP_CUSTODIAN,
        unix: NOW,
        epoch: 0,
        custodian: new_custodian.to_bytes(),
    };
    let ix = env.signed_ix(0, action);
    env.send(&[ix]).unwrap();
    env.advance(DELAY);
    // Set lockup is signed by the custodian alone: anyone may execute it.
    let ix = instruction::execute(&env.program, &env.bunker, &env.stake, vec![]);
    env.send(&[ix]).unwrap();
    let m = read_meta(&env.svm.get_account(&env.stake).unwrap().data).unwrap();
    assert_eq!(m.lockup_unix, NOW);
    assert_eq!(m.custodian, new_custodian);
    // The lockup has ended: the withdrawer alone can now withdraw.
    let to = Address::new_unique();
    let ix = stake::withdraw(
        &env.stake,
        &to,
        &env.withdrawer.pubkey(),
        &env.withdrawer.pubkey(),
        SOL,
    );
    env.as_withdrawer(&[ix]).unwrap();
    assert_eq!(env.lamports(&to), SOL);
}

#[test]
fn change_the_withdrawer_after_the_delay() {
    let mut env = Env::new();
    let new_w = Keypair::new();
    let ix = env.signed_ix(
        0,
        Action::ApproveAuthorizeWithdrawer {
            stake: env.stake.to_bytes(),
            new_withdrawer: new_w.pubkey().to_bytes(),
        },
    );
    env.send(&[ix]).unwrap();
    env.advance(DELAY);
    let ix = instruction::execute(
        &env.program,
        &env.bunker,
        &env.stake,
        vec![AccountMeta::new_readonly(env.withdrawer.pubkey(), true)],
    );
    env.as_withdrawer(&[ix]).unwrap();
    let m = read_meta(&env.svm.get_account(&env.stake).unwrap().data).unwrap();
    assert_eq!(m.withdrawer, new_w.pubkey());
    assert_eq!(m.custodian, env.bunker);
}

#[test]
fn protection_ends_when_the_lockup_expires() {
    // The limit this design lives with: once the lockup time passes, the withdrawer alone can withdraw again.
    let mut env = Env::new();
    env.set_time(LOCK_UNTIL + 1);
    let to = Address::new_unique();
    let ix = stake::withdraw(
        &env.stake,
        &to,
        &env.withdrawer.pubkey(),
        &env.withdrawer.pubkey(),
        SOL,
    );
    env.as_withdrawer(&[ix]).unwrap();
    assert_eq!(env.lamports(&to), SOL);
}

#[test]
fn rotate_moves_to_a_new_tree() {
    let mut env = Env::new();
    let ix = env.approve_withdraw(0, &Address::new_unique(), SOL);
    env.send(&[ix]).unwrap();
    let ix = env.signed_ix(
        RESERVED_START,
        Action::Rotate {
            new_root: tree(1).root(),
        },
    );
    env.send(&[ix]).unwrap();
    let s = env.state();
    assert_eq!(
        (s.epoch, s.next_leaf, s.next_reserved, s.pending.kind),
        (1, 0, RESERVED_START, 0)
    );
    assert_eq!(s.root, tree(1).root());
    // The old tree no longer signs; the new one does, from leaf 0.
    let to = Address::new_unique();
    let action = Action::ApproveWithdraw {
        stake: env.stake.to_bytes(),
        recipient: to.to_bytes(),
        lamports: SOL,
    };
    let ix = env.signed_ix_epoch(1, action, 0, NOW + 86_400);
    assert_eq!(custom(env.send(&[ix])), err(BunkerError::BadSignature));
    let ix = env.signed_ix_epoch(0, action, 1, NOW + 86_400);
    env.send(&[ix]).unwrap();
}

#[test]
fn init_is_bound_to_its_parameters() {
    let mut env = Env::new();
    // Again: refused.
    let data = instruction::init_data(&CLUSTER, &tree(0).root(), &pub_seed_of(&SEED), DELAY);
    let ix = instruction::init(&env.program, &env.bunker, &env.payer.pubkey(), data);
    assert_eq!(
        custom(env.send(&[ix])),
        err(BunkerError::AlreadyInitialized)
    );
    // Another delay at the same address: refused, the id would differ.
    let data = instruction::init_data(&CLUSTER, &tree(0).root(), &pub_seed_of(&SEED), 1);
    let ix = instruction::init(&env.program, &env.bunker, &env.payer.pubkey(), data);
    assert_eq!(custom(env.send(&[ix])), err(BunkerError::InvalidBunker));
    for (root, delay, e) in [
        ([0u8; 32], DELAY, BunkerError::ZeroRoot),
        (tree(1).root(), -1, BunkerError::InvalidDelay),
        (tree(1).root(), 400 * 86_400, BunkerError::InvalidDelay),
    ] {
        let id = bunker_id(&CLUSTER, &root, &pub_seed_of(&SEED), delay);
        let pda = Address::find_program_address(&[BUNKER_SEED, &id], &env.program).0;
        let ix = instruction::init(
            &env.program,
            &pda,
            &env.payer.pubkey(),
            instruction::init_data(&CLUSTER, &root, &pub_seed_of(&SEED), delay),
        );
        assert_eq!(custom(env.send(&[ix])), err(e));
    }
}
