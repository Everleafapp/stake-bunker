import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair, PublicKey, Transaction } from "@solana/web3.js";
import { BUNKER_SIZE, STAKE_PROGRAM, checkStake, createLockedTx, initializeIx, lockExistingTx, parseBunker, parseStake, setLockupIx, withdrawIx } from "../src/bunker.mjs";

const k = () => Keypair.generate().publicKey;
const BH = "11111111111111111111111111111111";

test("SetLockup encodes LockupArgs as the stake program reads it", () => {
  const stake = k();
  const c = k();
  const d = setLockupIx(stake, k(), { unix: 1_900_000_000, custodian: c }).data;
  assert.equal(d.readUInt32LE(0), 6);
  assert.equal(d[4], 1);
  assert.equal(d.readBigInt64LE(5), 1_900_000_000n);
  assert.equal(d[13], 0); // no epoch
  assert.equal(d[14], 1);
  assert.ok(d.subarray(15, 47).equals(c.toBuffer()));
  assert.equal(d.length, 47);
  assert.equal(setLockupIx(stake, k(), {}).data.length, 7);
});

test("Initialize and Withdraw layouts", () => {
  const [st, w, c] = [k(), k(), k()];
  const d = initializeIx(k(), { staker: st, withdrawer: w, lockUntil: 5, custodian: c }).data;
  assert.equal(d.length, 4 + 64 + 48);
  assert.ok(d.subarray(36, 68).equals(w.toBuffer()));
  assert.ok(d.subarray(84, 116).equals(c.toBuffer()));
  const wd = withdrawIx(k(), k(), w, 7n, c);
  assert.equal(wd.data.readUInt32LE(0), 4);
  assert.equal(wd.data.readBigUInt64LE(4), 7n);
  assert.equal(wd.keys.length, 6);
  assert.equal(withdrawIx(k(), k(), w, 7n).keys.length, 5);
});

test("built transactions are unsigned and need exactly the stated signers", () => {
  const [stake, w, b] = [k(), k(), k()];
  const tx = Transaction.from(Buffer.from(lockExistingTx({ stake, withdrawer: w, bunker: b, lockUntil: 9, recentBlockhash: BH }), "base64"));
  assert.ok(tx.signatures.every((s) => s.signature === null));
  assert.deepEqual(tx.signatures.map((s) => s.publicKey.toBase58()), [w.toBase58()]);
  const payer = k();
  const tx2 = Transaction.from(Buffer.from(createLockedTx({ payer, stake, staker: payer, withdrawer: w, bunker: b, lockUntil: 9, lamports: 10, rentExempt: 5, recentBlockhash: BH }), "base64"));
  assert.ok(tx2.signatures.every((s) => s.signature === null));
  assert.deepEqual(new Set(tx2.signatures.map((s) => s.publicKey.toBase58())), new Set([payer.toBase58(), stake.toBase58()]));
  assert.ok(tx2.instructions[1].programId.equals(STAKE_PROGRAM));
});

function stakeData({ withdrawer, unix, custodian }) {
  const d = Buffer.alloc(200);
  d.writeUInt32LE(1, 0);
  d.set(k().toBuffer(), 12);
  d.set(withdrawer.toBuffer(), 44);
  d.writeBigInt64LE(BigInt(unix), 76);
  d.set(custodian.toBuffer(), 92);
  return d;
}

function bunkerData({ pendingStake } = {}) {
  const d = Buffer.alloc(BUNKER_SIZE);
  d.write("LEAFBNK1", 0);
  d[8] = 1;
  d.writeBigInt64LE(604800n, 150);
  if (pendingStake) {
    d[158] = 1;
    d.set(pendingStake.toBuffer(), 159);
    d.writeBigUInt64LE(5n, 223);
    d.writeBigInt64LE(2_000_000_000n, 248);
  }
  return d;
}

function fakeConn(accounts) {
  return { getAccountInfo: async (p) => accounts.get(p.toBase58()) ?? null };
}

test("parsers read what the program writes", () => {
  const w = k();
  const m = parseStake(stakeData({ withdrawer: w, unix: 42, custodian: w }));
  assert.equal(m.lockupUnix, 42);
  assert.ok(m.withdrawer.equals(w));
  assert.equal(parseStake(Buffer.alloc(200)), null);
  const s = k();
  const b = parseBunker(bunkerData({ pendingStake: s }));
  assert.equal(b.delaySeconds, 604800);
  assert.equal(b.pending.kind, "withdraw");
  assert.ok(b.pending.stake.equals(s));
  assert.equal(parseBunker(Buffer.alloc(BUNKER_SIZE)), null);
});

test("check: guarded, pending, foreign custodian and expired lockups", async () => {
  const program = k();
  const [stake, w, bunker, other] = [k(), k(), k(), k()];
  const now = 1_800_000_000;
  const accts = (unix, custodian, bdata = bunkerData()) =>
    new Map([
      [stake.toBase58(), { owner: STAKE_PROGRAM, data: stakeData({ withdrawer: w, unix, custodian }) }],
      [bunker.toBase58(), { owner: program, data: bdata }],
      [other.toBase58(), { owner: k(), data: Buffer.alloc(0) }],
    ]);
  let r = await checkStake(fakeConn(accts(now + 100, bunker)), stake, program, { now, epoch: 0 });
  assert.match(r.verdict, /^guarded by a bunker until/);
  assert.equal(r.secondsLeft, 100);
  r = await checkStake(fakeConn(accts(now + 100, bunker, bunkerData({ pendingStake: stake }))), stake, program, { now, epoch: 0 });
  assert.match(r.verdict, /PENDING/);
  r = await checkStake(fakeConn(accts(now + 100, other)), stake, program, { now, epoch: 0 });
  assert.match(r.verdict, /not a bunker/);
  r = await checkStake(fakeConn(accts(now - 1, bunker)), stake, program, { now, epoch: 0 });
  assert.match(r.verdict, /^not protected/);
  r = await checkStake(fakeConn(new Map()), stake, program, { now, epoch: 0 });
  assert.equal(r.verdict, "not found");
  // A bunker-shaped account owned by another program does not count.
  r = await checkStake(fakeConn(accts(now + 100, bunker)), stake, new PublicKey(k()), { now, epoch: 0 });
  assert.match(r.verdict, /not a bunker/);
});
