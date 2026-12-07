//! Instruction handlers.

use crate::digest::{
    digest, Action, Signed, ACTION_AUTHORIZE_WITHDRAWER, ACTION_SET_LOCKUP, ACTION_WITHDRAW,
    LOCKUP_CUSTODIAN, LOCKUP_EPOCH, LOCKUP_UNIX,
};
use crate::error::BunkerError;
use crate::instruction::BunkerInstruction;
use crate::stake::{self, STAKE_PROGRAM};
use crate::state::{
    bunker_id, BunkerState, Pending, BUNKER_SEED, BUNKER_SIZE, MAX_DELAY_SECONDS, RESERVED_START,
};
use leaf_wots::{verify, LEAVES};
use solana_program::{
    account_info::{next_account_info, AccountInfo},
    entrypoint::ProgramResult,
    msg,
    program::invoke_signed,
    program_error::ProgramError,
    pubkey::Pubkey,
    sysvar::{clock::Clock, rent::Rent, Sysvar},
};
use solana_system_interface::{instruction as system_instruction, program as system_program};

pub fn process(program_id: &Pubkey, accounts: &[AccountInfo], data: &[u8]) -> ProgramResult {
    match BunkerInstruction::unpack(data)? {
        BunkerInstruction::Init {
            cluster,
            first_root,
            pub_seed,
            delay_seconds,
        } => init(
            program_id,
            accounts,
            cluster,
            first_root,
            pub_seed,
            delay_seconds,
        ),
        BunkerInstruction::Signed {
            signed,
            proof,
            action,
        } => signed_action(program_id, accounts, signed, proof, action),
        BunkerInstruction::Execute => execute(program_id, accounts),
    }
}

fn init(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    cluster: [u8; 32],
    first_root: [u8; 32],
    pub_seed: [u8; 32],
    delay_seconds: i64,
) -> ProgramResult {
    let it = &mut accounts.iter();
    let bunker = next_account_info(it)?;
    let payer = next_account_info(it)?;
    let system = next_account_info(it)?;
    if !payer.is_signer || !payer.is_writable || !bunker.is_writable {
        return Err(ProgramError::MissingRequiredSignature);
    }
    if *system.key != system_program::ID {
        return Err(ProgramError::IncorrectProgramId);
    }
    if first_root == [0u8; 32] {
        return Err(BunkerError::ZeroRoot.into());
    }
    if !(0..=MAX_DELAY_SECONDS).contains(&delay_seconds) {
        return Err(BunkerError::InvalidDelay.into());
    }
    let id = bunker_id(&cluster, &first_root, &pub_seed, delay_seconds);
    let (pda, bump) = Pubkey::find_program_address(&[BUNKER_SEED, &id], program_id);
    if *bunker.key != pda {
        return Err(BunkerError::InvalidBunker.into());
    }
    if bunker.owner == program_id {
        return Err(BunkerError::AlreadyInitialized.into());
    }
    create_pda(
        program_id,
        payer,
        bunker,
        system,
        BUNKER_SIZE,
        &[BUNKER_SEED, &id, &[bump]],
    )?;
    let state = BunkerState {
        bump,
        bunker_id: id,
        cluster,
        root: first_root,
        pub_seed,
        epoch: 0,
        next_leaf: 0,
        next_reserved: RESERVED_START,
        delay_seconds,
        pending: Pending::default(),
    };
    state.pack(&mut bunker.try_borrow_mut_data()?)
}

fn signed_action(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    signed: Signed,
    proof: &[u8],
    action: Action,
) -> ProgramResult {
    let it = &mut accounts.iter();
    let bunker = next_account_info(it)?;
    let relayer = next_account_info(it)?;
    if !relayer.is_signer {
        return Err(ProgramError::MissingRequiredSignature);
    }
    let mut state = load_bunker(program_id, bunker)?;
    let now = Clock::get()?.unix_timestamp;
    if now > signed.expires_at {
        return Err(BunkerError::Expired.into());
    }
    let leaf = signed.leaf;
    if leaf >= LEAVES {
        return Err(BunkerError::LeafOutOfRange.into());
    }
    let reserved = leaf >= RESERVED_START;
    if reserved && !action.is_management() {
        return Err(BunkerError::ReservedLeafAction.into());
    }
    if leaf
        < if reserved {
            state.next_reserved
        } else {
            state.next_leaf
        }
    {
        return Err(BunkerError::LeafUsed.into());
    }
    let d = digest(
        &state.cluster,
        &program_id.to_bytes(),
        &bunker.key.to_bytes(),
        state.epoch,
        &signed,
        &action,
    );
    if !verify(
        proof,
        &d,
        &state.root,
        &state.pub_seed,
        0,
        state.epoch,
        leaf,
    ) {
        return Err(BunkerError::BadSignature.into());
    }
    if reserved {
        state.next_reserved = leaf + 1;
    } else {
        state.next_leaf = leaf + 1;
    }
    let ready_at = now.saturating_add(state.delay_seconds);
    let base = Pending {
        kind: action.tag(),
        ready_at,
        leaf,
        ..Pending::default()
    };
    match action {
        Action::ApproveWithdraw {
            stake,
            recipient,
            lamports,
        } => {
            state.pending = Pending {
                stake,
                account: recipient,
                lamports,
                ..base
            };
        }
        Action::ApproveSetLockup {
            stake,
            flags,
            unix,
            epoch,
            custodian,
        } => {
            state.pending = Pending {
                stake,
                account: custodian,
                unix,
                lockup_epoch: epoch,
                flags,
                ..base
            };
        }
        Action::ApproveAuthorizeWithdrawer {
            stake,
            new_withdrawer,
        } => {
            state.pending = Pending {
                stake,
                account: new_withdrawer,
                ..base
            };
        }
        Action::Cancel => {
            if !state.clear_pending() {
                return Err(BunkerError::NothingPending.into());
            }
        }
        Action::Rotate { new_root } => {
            if new_root == [0u8; 32] {
                return Err(BunkerError::ZeroRoot.into());
            }
            state.rotate(new_root);
        }
    }
    if state.pending.kind != 0 {
        msg!(
            "approval {} pending, ready at {}",
            state.pending.kind,
            ready_at
        );
    }
    state.pack(&mut bunker.try_borrow_mut_data()?)
}

/// Sign the pending stake instruction as custodian, after the delay. Anyone may call; the stake program still needs
/// the withdrawer's own signature for withdrawals and withdrawer changes.
fn execute(program_id: &Pubkey, accounts: &[AccountInfo]) -> ProgramResult {
    let it = &mut accounts.iter();
    let bunker = next_account_info(it)?;
    let stake_acc = next_account_info(it)?;
    let clock = next_account_info(it)?;
    let history = next_account_info(it)?;
    let stake_program = next_account_info(it)?;
    let mut state = load_bunker(program_id, bunker)?;
    let p = core::mem::take(&mut state.pending);
    if p.kind == 0 {
        return Err(BunkerError::NothingPending.into());
    }
    if Clock::get()?.unix_timestamp < p.ready_at {
        return Err(BunkerError::NotReady.into());
    }
    if *stake_program.key != STAKE_PROGRAM {
        return Err(BunkerError::InvalidStakeProgram.into());
    }
    if stake_acc.key.to_bytes() != p.stake {
        return Err(BunkerError::PendingMismatch.into());
    }
    let seeds: &[&[u8]] = &[BUNKER_SEED, &state.bunker_id, &[state.bump]];
    match p.kind {
        ACTION_WITHDRAW => {
            let recipient = next_account_info(it)?;
            let withdrawer = next_account_info(it)?;
            if recipient.key.to_bytes() != p.account {
                return Err(BunkerError::PendingMismatch.into());
            }
            let ix = stake::withdraw(
                stake_acc.key,
                recipient.key,
                withdrawer.key,
                bunker.key,
                p.lamports,
            );
            invoke_signed(
                &ix,
                &[
                    stake_acc.clone(),
                    recipient.clone(),
                    clock.clone(),
                    history.clone(),
                    withdrawer.clone(),
                    bunker.clone(),
                ],
                &[seeds],
            )?;
            msg!("withdrawal approved and executed");
        }
        ACTION_SET_LOCKUP => {
            let unix = (p.flags & LOCKUP_UNIX != 0).then_some(p.unix);
            let epoch = (p.flags & LOCKUP_EPOCH != 0).then_some(p.lockup_epoch);
            let custodian = Pubkey::new_from_array(p.account);
            let ix = stake::set_lockup(
                stake_acc.key,
                bunker.key,
                unix,
                epoch,
                (p.flags & LOCKUP_CUSTODIAN != 0).then_some(&custodian),
            );
            invoke_signed(&ix, &[stake_acc.clone(), bunker.clone()], &[seeds])?;
            msg!("lockup change approved and executed");
        }
        ACTION_AUTHORIZE_WITHDRAWER => {
            let withdrawer = next_account_info(it)?;
            let ix = stake::authorize_withdrawer(
                stake_acc.key,
                withdrawer.key,
                bunker.key,
                &Pubkey::new_from_array(p.account),
            );
            invoke_signed(
                &ix,
                &[
                    stake_acc.clone(),
                    clock.clone(),
                    withdrawer.clone(),
                    bunker.clone(),
                ],
                &[seeds],
            )?;
            msg!("withdrawer change approved and executed");
        }
        _ => return Err(ProgramError::InvalidAccountData),
    }
    state.pack(&mut bunker.try_borrow_mut_data()?)
}

fn load_bunker(program_id: &Pubkey, bunker: &AccountInfo) -> Result<BunkerState, ProgramError> {
    if bunker.owner != program_id || !bunker.is_writable {
        return Err(BunkerError::InvalidBunker.into());
    }
    let state =
        BunkerState::unpack(&bunker.try_borrow_data()?).map_err(|_| BunkerError::InvalidBunker)?;
    let pda =
        Pubkey::create_program_address(&[BUNKER_SEED, &state.bunker_id, &[state.bump]], program_id)
            .map_err(|_| BunkerError::InvalidBunker)?;
    if pda != *bunker.key {
        return Err(BunkerError::InvalidBunker.into());
    }
    Ok(state)
}

fn create_pda<'a>(
    program_id: &Pubkey,
    payer: &AccountInfo<'a>,
    target: &AccountInfo<'a>,
    system: &AccountInfo<'a>,
    size: usize,
    seeds: &[&[u8]],
) -> ProgramResult {
    let rent = Rent::get()?.minimum_balance(size);
    let have = target.lamports();
    if have == 0 {
        let ix = system_instruction::create_account(
            payer.key,
            target.key,
            rent,
            size as u64,
            program_id,
        );
        return invoke_signed(
            &ix,
            &[payer.clone(), target.clone(), system.clone()],
            &[seeds],
        );
    }
    if *target.owner != system_program::ID || !target.data_is_empty() {
        return Err(ProgramError::AccountAlreadyInitialized);
    }
    if have < rent {
        let ix = system_instruction::transfer(payer.key, target.key, rent - have);
        solana_program::program::invoke(&ix, &[payer.clone(), target.clone(), system.clone()])?;
    }
    invoke_signed(
        &system_instruction::allocate(target.key, size as u64),
        &[target.clone(), system.clone()],
        &[seeds],
    )?;
    invoke_signed(
        &system_instruction::assign(target.key, program_id),
        &[target.clone(), system.clone()],
        &[seeds],
    )
}
