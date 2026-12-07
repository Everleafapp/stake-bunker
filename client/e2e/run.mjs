/**
 * End to end on a local solana-test-validator (scripts/e2e.sh starts one with the bunker loaded):
 *
 *   1. initialise a bunker (delay from --delay) and create a stake account born locked, the bunker as custodian
 *   2. the withdrawer key alone tries to withdraw: the stake program refuses (lockup in force)
 *   3. approve a withdrawal (leaf 0), cancel it (leaf 1): execute refuses
 *   4. approve again (leaf 2): execute refuses before the delay, then after it the stake program pays out
 *   5. the read-only check reports each state
 *
 *   node e2e/run.mjs --rpc http://127.0.0.1:8899 --bunker-program <id> [--delay 8]
 *
 * Every key and the WOTS secret are throwaway, made in a temporary folder that is deleted at the end. Refuses any RPC
 * that is not a local validator.
 */
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { randomBytes } from "node:crypto";
import { fileURLToPath } from "node:url";
import { ComputeBudgetProgram, Connection, Keypair, LAMPORTS_PER_SOL, PublicKey, SystemProgram, Transaction, TransactionInstruction, sendAndConfirmTransaction } from "@solana/web3.js";
import { STAKE_SIZE, checkStake, createLockedTx, executeWithdrawIx, withdrawIx } from "../src/bunker.mjs";
import { v1Wire } from "./v1.mjs";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const arg = (n, d) => {
  const i = process.argv.indexOf(`--${n}`);
  return i >= 0 ? process.argv[i + 1] : d;
};
const rpc = arg("rpc", "http://127.0.0.1:8899");
if (!/^http:\/\/(127\.0\.0\.1|localhost)[:/]/.test(rpc)) throw new Error("local validators only");
const program = new PublicKey(arg("bunker-program"));
const delay = Number(arg("delay", "8"));
const MAINNET = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";
const DEVNET = "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG";
const TESTNET = "4uhcVJyU9pJkvQyS88uRDiswHXSCkY3zQawwpjk2NsNY";

const conn = new Connection(rpc, "confirmed");
const genesis = await conn.getGenesisHash();
if ([MAINNET, DEVNET, TESTNET].includes(genesis)) throw new Error("refusing a public cluster");
const cluster = Buffer.from(new PublicKey(genesis).toBytes()).toString("hex");

const tmp = mkdtempSync(join(tmpdir(), "bunker-e2e-"));
const log = [];
const note = (k, v) => {
  log.push([k, v]);
  console.log(k.padEnd(30), v);
};
const tool = (...a) => JSON.parse(execFileSync(join(ROOT, "target/release/bunker-tool"), a, { encoding: "utf8" }));

let nonce = 0;
/** Legacy send. A varying compute-unit limit keeps repeated identical instructions distinct transactions. */
async function send(ixs, signers) {
  const cu = ComputeBudgetProgram.setComputeUnitLimit({ units: 400_000 + nonce++ });
  return sendAndConfirmTransaction(conn, new Transaction().add(cu, ...ixs), signers, { commitment: "confirmed" });
}

async function sendV1(ixs, signers) {
  const { blockhash, lastValidBlockHeight } = await conn.getLatestBlockhash("confirmed");
  const wire = v1Wire(ixs, signers, blockhash);
  const sig = await conn.sendRawTransaction(wire, { preflightCommitment: "confirmed" });
  const r = await conn.confirmTransaction({ signature: sig, blockhash, lastValidBlockHeight }, "confirmed");
  if (r.value.err) throw new Error(`${sig} failed: ${JSON.stringify(r.value.err)}`);
  return { sig, bytes: wire.length };
}

async function expectFail(p, code) {
  try {
    await p;
  } catch (e) {
    const s = String(e.message ?? e) + JSON.stringify(e.logs ?? "");
    if (s.includes(`"Custom":${code}`) || s.includes(`custom program error: 0x${code.toString(16)}`)) return;
    throw new Error(`expected custom error ${code}, got: ${s.slice(0, 400)}`);
  }
  throw new Error(`expected custom error ${code}, but it succeeded`);
}

async function clusterNow() {
  const slot = await conn.getSlot("confirmed");
  return { now: (await conn.getBlockTime(slot)) ?? Math.floor(Date.now() / 1000), epoch: (await conn.getEpochInfo()).epoch };
}

const owner = Keypair.generate();
const withdrawer = Keypair.generate();
const seedFile = join(tmp, "wots.seed");
writeFileSync(seedFile, randomBytes(32).toString("hex"), { mode: 0o600 });

try {
  for (const k of [owner, withdrawer]) await conn.confirmTransaction(await conn.requestAirdrop(k.publicKey, 20 * LAMPORTS_PER_SOL), "confirmed");

  // 1. bunker, and a stake account born locked to it
  const keys = tool("keys", "--seed-file", seedFile);
  const { bunker: bunkerAddr } = tool("address", "--program", program.toBase58(), "--cluster", cluster, "--root", keys.root, "--pub-seed", keys.pub_seed, "--delay", String(delay));
  const bunker = new PublicKey(bunkerAddr);
  await send(
    [
      new TransactionInstruction({
        programId: program,
        keys: [
          { pubkey: bunker, isSigner: false, isWritable: true },
          { pubkey: owner.publicKey, isSigner: true, isWritable: true },
          { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
        ],
        data: Buffer.from(tool("init-data", "--cluster", cluster, "--root", keys.root, "--pub-seed", keys.pub_seed, "--delay", String(delay)).data, "hex"),
      }),
    ],
    [owner],
  );
  note("bunker initialised", `delay ${delay} s`);

  const stakeKp = Keypair.generate();
  const stake = stakeKp.publicKey;
  const { now } = await clusterNow();
  const lockUntil = now + 3600;
  const { blockhash } = await conn.getLatestBlockhash("confirmed");
  const rentExempt = await conn.getMinimumBalanceForRentExemption(STAKE_SIZE);
  const unsigned = createLockedTx({ payer: owner.publicKey, stake, staker: owner.publicKey, withdrawer: withdrawer.publicKey, bunker, lockUntil, lamports: 5 * LAMPORTS_PER_SOL, rentExempt, recentBlockhash: blockhash });
  const tx = Transaction.from(Buffer.from(unsigned, "base64"));
  tx.partialSign(owner, stakeKp);
  const sig = await conn.sendRawTransaction(tx.serialize());
  await conn.confirmTransaction(sig, "confirmed");
  note("stake account", "5 SOL, created from the unsigned transaction, locked 1 h, custodian = bunker");
  note("check", (await checkStake(conn, stake, program, await clusterNow())).verdict);

  // 2. the withdrawer key alone
  const thief = Keypair.generate().publicKey;
  await expectFail(send([withdrawIx(stake, thief, withdrawer.publicKey, LAMPORTS_PER_SOL)], [withdrawer]), 1);
  note("withdraw with the key alone", "refused by the stake program (LockupInForce)");

  // 3. approve, cancel
  const recipient = Keypair.generate().publicKey;
  const expires = String(lockUntil);
  const sArgs = ["--seed-file", seedFile, "--epoch", "0", "--program", program.toBase58(), "--bunker", bunker.toBase58(), "--cluster", cluster, "--expires", expires];
  const signedIx = (leaf, action, extra) =>
    new TransactionInstruction({
      programId: program,
      keys: [
        { pubkey: bunker, isSigner: false, isWritable: true },
        { pubkey: owner.publicKey, isSigner: true, isWritable: false },
      ],
      data: Buffer.from(tool("sign", ...sArgs, "--leaf", String(leaf), "--action", action, ...extra).data, "hex"),
    });
  const wArgs = ["--stake", stake.toBase58(), "--recipient", recipient.toBase58(), "--lamports", String(2 * LAMPORTS_PER_SOL)];
  const exec = executeWithdrawIx(program, bunker, stake, recipient, withdrawer.publicKey);
  const a0 = await sendV1([signedIx(0, "withdraw", wArgs)], [owner]);
  note("approve withdraw (leaf 0)", `v1 transaction, ${a0.bytes} bytes`);
  note("check", (await checkStake(conn, stake, program, await clusterNow())).verdict);
  const c1 = await sendV1([signedIx(1, "cancel", [])], [owner]);
  note("cancel (leaf 1)", `v1 transaction, ${c1.bytes} bytes`);
  await expectFail(send([exec], [withdrawer]), 8);
  note("execute after cancel", "refused (NothingPending)");

  // 4. approve again; too early; after the delay
  const a2 = await sendV1([signedIx(2, "withdraw", wArgs)], [owner]);
  note("approve withdraw (leaf 2)", `v1 transaction, ${a2.bytes} bytes`);
  await expectFail(send([exec], [withdrawer]), 9);
  note("execute before the delay", "refused (NotReady)");
  await expectFail(sendV1([signedIx(2, "cancel", [])], [owner]), 5);
  note("leaf 2 again", "refused (LeafUsed)");
  await new Promise((r) => setTimeout(r, (delay + 2) * 1000));
  const ex = await send([exec], [withdrawer]);
  const exTx = await conn.getTransaction(ex, { commitment: "confirmed", maxSupportedTransactionVersion: 1 });
  const got = await conn.getBalance(recipient, "confirmed");
  note("execute after the delay", `withdrawn through a stake CPI signed by the bunker, ${exTx.meta.computeUnitsConsumed} CU`);
  note("recipient balance", `${got / LAMPORTS_PER_SOL} SOL`);
  if (got !== 2 * LAMPORTS_PER_SOL) throw new Error("the withdrawal did not arrive");
  if ((await conn.getBalance(thief)) !== 0) throw new Error("the thief got something");
  note("check", (await checkStake(conn, stake, program, await clusterNow())).verdict);
  note("result", "PASS");
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
writeFileSync(join(ROOT, "target", "e2e-last.json"), JSON.stringify(log, null, 2));
