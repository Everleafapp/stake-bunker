#!/usr/bin/env node
/**
 *   stake-bunker check          --rpc URL --program ID --stake ADDR
 *   stake-bunker lock-existing  --rpc URL --stake ADDR --withdrawer ADDR --bunker ADDR --until UNIX|ISO
 *   stake-bunker create-locked  --rpc URL --payer ADDR --stake ADDR --staker ADDR --withdrawer ADDR --bunker ADDR
 *                               --until UNIX|ISO --sol N
 *
 * The RPC is only read (blockhash, rent, accounts). Transactions are printed UNSIGNED as base64 for your own wallet
 * to inspect and sign; this tool takes no keys.
 */
import { Connection, LAMPORTS_PER_SOL, PublicKey } from "@solana/web3.js";
import { STAKE_SIZE, checkStake, createLockedTx, lockExistingTx } from "./bunker.mjs";

const [cmd, ...rest] = process.argv.slice(2);
const args = {};
for (let i = 0; i < rest.length; i += 2) {
  if (!rest[i].startsWith("--") || rest[i + 1] === undefined) fail(`bad argument ${rest[i]}`);
  args[rest[i].slice(2)] = rest[i + 1];
}
function fail(m) {
  console.error(`stake-bunker: ${m}`);
  process.exit(2);
}
const need = (k) => args[k] ?? fail(`missing --${k}`);
const key = (k) => {
  try {
    return new PublicKey(need(k));
  } catch {
    fail(`--${k} is not an address`);
  }
};
const until = () => {
  const v = need("until");
  const t = /^\d+$/.test(v) ? Number(v) : Math.floor(Date.parse(v) / 1000);
  if (!Number.isFinite(t)) fail("--until must be unix seconds or an ISO date");
  return t;
};

const conn = new Connection(need("rpc"), "confirmed");
const say = (o) => console.log(JSON.stringify(o, null, 2));

if (cmd === "check") {
  const info = await conn.getEpochInfo();
  const slot = await conn.getSlot();
  const now = await conn.getBlockTime(slot);
  say(await checkStake(conn, key("stake"), key("program"), { now: now ?? Math.floor(Date.now() / 1000), epoch: info.epoch }));
} else if (cmd === "lock-existing") {
  const { blockhash } = await conn.getLatestBlockhash();
  say({ unsigned: lockExistingTx({ stake: key("stake"), withdrawer: key("withdrawer"), bunker: key("bunker"), lockUntil: until(), recentBlockhash: blockhash }), signers: ["withdrawer"] });
} else if (cmd === "create-locked") {
  const { blockhash } = await conn.getLatestBlockhash();
  const sol = Number(need("sol"));
  if (!(sol > 0)) fail("--sol must be positive");
  const rentExempt = await conn.getMinimumBalanceForRentExemption(STAKE_SIZE);
  say({
    unsigned: createLockedTx({ payer: key("payer"), stake: key("stake"), staker: key("staker"), withdrawer: key("withdrawer"), bunker: key("bunker"), lockUntil: until(), lamports: Math.round(sol * LAMPORTS_PER_SOL), rentExempt, recentBlockhash: blockhash }),
    signers: ["payer", "stake (the new account)"],
  });
} else {
  fail("commands: check, lock-existing, create-locked");
}
