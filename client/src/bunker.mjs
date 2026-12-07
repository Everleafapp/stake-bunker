/**
 * Stake Bunker client. Two things only:
 *
 *   - build UNSIGNED transactions that put a stake account under a bunker (lockup custodian = the bunker), for the
 *     owner to review and sign in their own wallet;
 *   - read a stake account and say whether a bunker guards it, until when, and what is pending. Read-only.
 *
 * It never asks for, reads or holds a private key.
 */
import { PublicKey, SystemProgram, Transaction, TransactionInstruction } from "@solana/web3.js";

export const STAKE_PROGRAM = new PublicKey("Stake11111111111111111111111111111111111111");
export const RENT_SYSVAR = new PublicKey("SysvarRent111111111111111111111111111111111");
export const CLOCK_SYSVAR = new PublicKey("SysvarC1ock11111111111111111111111111111111");
export const STAKE_HISTORY = new PublicKey("SysvarStakeHistory1111111111111111111111111");
export const STAKE_SIZE = 200;
export const BUNKER_DISCRIMINATOR = Buffer.from("LEAFBNK1");
export const BUNKER_SIZE = 264;

const u32 = (n) => {
  const b = Buffer.alloc(4);
  b.writeUInt32LE(n);
  return b;
};
const i64 = (n) => {
  const b = Buffer.alloc(8);
  b.writeBigInt64LE(BigInt(n));
  return b;
};
const u64 = (n) => {
  const b = Buffer.alloc(8);
  b.writeBigUInt64LE(BigInt(n));
  return b;
};

/** Stake Initialize (0): Authorized { staker, withdrawer }, Lockup { unix_timestamp, epoch, custodian }. */
export function initializeIx(stake, { staker, withdrawer, lockUntil, custodian }) {
  return new TransactionInstruction({
    programId: STAKE_PROGRAM,
    keys: [
      { pubkey: stake, isSigner: false, isWritable: true },
      { pubkey: RENT_SYSVAR, isSigner: false, isWritable: false },
    ],
    data: Buffer.concat([u32(0), staker.toBuffer(), withdrawer.toBuffer(), i64(lockUntil), u64(0), custodian.toBuffer()]),
  });
}

/** Stake SetLockup (6) with LockupArgs { Option<i64>, Option<u64>, Option<Pubkey> }; `signer` is the withdrawer
 * when no lockup is in force, else the current custodian. */
export function setLockupIx(stake, signer, { unix, epoch, custodian } = {}) {
  const opt = (v, enc) => (v === undefined ? Buffer.from([0]) : Buffer.concat([Buffer.from([1]), enc(v)]));
  return new TransactionInstruction({
    programId: STAKE_PROGRAM,
    keys: [
      { pubkey: stake, isSigner: false, isWritable: true },
      { pubkey: signer, isSigner: true, isWritable: false },
    ],
    data: Buffer.concat([u32(6), opt(unix, i64), opt(epoch, u64), opt(custodian, (c) => c.toBuffer())]),
  });
}

/** Stake Withdraw (4); the custodian slot is optional and only matters while a lockup is in force. */
export function withdrawIx(stake, recipient, withdrawer, lamports, custodian) {
  const keys = [
    { pubkey: stake, isSigner: false, isWritable: true },
    { pubkey: recipient, isSigner: false, isWritable: true },
    { pubkey: CLOCK_SYSVAR, isSigner: false, isWritable: false },
    { pubkey: STAKE_HISTORY, isSigner: false, isWritable: false },
    { pubkey: withdrawer, isSigner: true, isWritable: false },
  ];
  if (custodian) keys.push({ pubkey: custodian, isSigner: true, isWritable: false });
  return new TransactionInstruction({ programId: STAKE_PROGRAM, keys, data: Buffer.concat([u32(4), u64(lamports)]) });
}

/** Bunker Execute (2) for a pending withdrawal; the withdrawer signs the transaction. */
export function executeWithdrawIx(bunkerProgram, bunker, stake, recipient, withdrawer) {
  return new TransactionInstruction({
    programId: bunkerProgram,
    keys: [
      { pubkey: bunker, isSigner: false, isWritable: true },
      { pubkey: stake, isSigner: false, isWritable: true },
      { pubkey: CLOCK_SYSVAR, isSigner: false, isWritable: false },
      { pubkey: STAKE_HISTORY, isSigner: false, isWritable: false },
      { pubkey: STAKE_PROGRAM, isSigner: false, isWritable: false },
      { pubkey: recipient, isSigner: false, isWritable: true },
      { pubkey: withdrawer, isSigner: true, isWritable: false },
    ],
    data: Buffer.from([2]),
  });
}

function unsigned(ixs, feePayer, recentBlockhash) {
  const tx = new Transaction({ feePayer, recentBlockhash }).add(...ixs);
  return tx.serialize({ requireAllSignatures: false, verifySignatures: false }).toString("base64");
}

/**
 * Put an existing stake account under a bunker: one SetLockup signed by the withdrawer, setting the lock time and the
 * bunker as custodian. Only possible while no other lockup is in force. Returns the unsigned transaction (base64).
 */
export function lockExistingTx({ stake, withdrawer, bunker, lockUntil, feePayer = withdrawer, recentBlockhash }) {
  return unsigned([setLockupIx(stake, withdrawer, { unix: lockUntil, custodian: bunker })], feePayer, recentBlockhash);
}

/**
 * A new stake account born locked: create it and Initialize it with the bunker as custodian, in one transaction. The
 * new stake account's key must sign too (it is being created). Delegate it afterwards as usual; delegation is not
 * covered by the lockup. Returns the unsigned transaction (base64).
 */
export function createLockedTx({ payer, stake, staker, withdrawer, bunker, lockUntil, lamports, rentExempt, recentBlockhash }) {
  const create = SystemProgram.createAccount({ fromPubkey: payer, newAccountPubkey: stake, lamports: rentExempt + lamports, space: STAKE_SIZE, programId: STAKE_PROGRAM });
  return unsigned([create, initializeIx(stake, { staker, withdrawer, lockUntil, custodian: bunker })], payer, recentBlockhash);
}

/** Parse a stake account's meta (tags 1 Initialized, 2 Stake). */
export function parseStake(data) {
  if (data.length < 124) return null;
  const tag = data.readUInt32LE(0);
  if (tag !== 1 && tag !== 2) return null;
  return {
    state: tag === 1 ? "initialized" : "delegated",
    staker: new PublicKey(data.subarray(12, 44)),
    withdrawer: new PublicKey(data.subarray(44, 76)),
    lockupUnix: Number(data.readBigInt64LE(76)),
    lockupEpoch: Number(data.readBigUInt64LE(84)),
    custodian: new PublicKey(data.subarray(92, 124)),
  };
}

/** Parse a bunker account (state.rs in the program). */
export function parseBunker(data) {
  if (data.length !== BUNKER_SIZE || !data.subarray(0, 8).equals(BUNKER_DISCRIMINATOR) || data[8] !== 1) return null;
  const kinds = { 0: null, 1: "withdraw", 2: "set-lockup", 3: "authorize-withdrawer" };
  const kind = data[158];
  return {
    epoch: data.readUInt32LE(138),
    nextLeaf: data.readUInt32LE(142),
    nextReserved: data.readUInt32LE(146),
    delaySeconds: Number(data.readBigInt64LE(150)),
    pending: kind
      ? {
          kind: kinds[kind] ?? `unknown ${kind}`,
          stake: new PublicKey(data.subarray(159, 191)),
          account: new PublicKey(data.subarray(191, 223)),
          lamports: data.readBigUInt64LE(223).toString(),
          readyAt: Number(data.readBigInt64LE(248)),
        }
      : null,
  };
}

/**
 * Read-only check of a stake account. `now` is the cluster's unix time and `epoch` its epoch (from the Clock sysvar
 * or getEpochInfo); `bunkerProgram` is the bunker program id the caller trusts.
 */
export async function checkStake(conn, stake, bunkerProgram, { now, epoch }) {
  const acc = await conn.getAccountInfo(stake);
  if (!acc) return { stake: stake.toBase58(), verdict: "not found" };
  if (!acc.owner.equals(STAKE_PROGRAM)) return { stake: stake.toBase58(), verdict: "not a stake account" };
  const m = parseStake(acc.data);
  if (!m) return { stake: stake.toBase58(), verdict: "uninitialised stake account" };
  const inForce = m.lockupUnix > now || m.lockupEpoch > epoch;
  const out = {
    stake: stake.toBase58(),
    state: m.state,
    withdrawer: m.withdrawer.toBase58(),
    custodian: m.custodian.toBase58(),
    lockupUntil: m.lockupUnix ? new Date(m.lockupUnix * 1000).toISOString() : null,
    lockupEpoch: m.lockupEpoch,
    lockupInForce: inForce,
  };
  if (!inForce) return { ...out, verdict: "not protected: no lockup in force, the withdrawer key alone can withdraw" };
  const c = await conn.getAccountInfo(m.custodian);
  const b = c && c.owner.equals(bunkerProgram) ? parseBunker(c.data) : null;
  if (!b) return { ...out, verdict: "locked, but the custodian is not a bunker of this program" };
  const pending = b.pending && b.pending.stake.equals(stake) ? b.pending : null;
  return {
    ...out,
    bunker: { delaySeconds: b.delaySeconds, epoch: b.epoch, leavesUsed: b.nextLeaf, pending: b.pending ? { ...b.pending, stake: b.pending.stake.toBase58(), account: b.pending.account.toBase58(), forThisStake: !!pending } : null },
    secondsLeft: m.lockupUnix - now,
    verdict: pending
      ? `guarded by a bunker; an approved ${pending.kind} is PENDING for this account, ready at ${new Date(pending.readyAt * 1000).toISOString()}: cancel it if it is not yours`
      : "guarded by a bunker until the lockup ends; renew the lockup at least one bunker delay before then",
  };
}
