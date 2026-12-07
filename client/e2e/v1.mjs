/**
 * A v1 transaction (SIMD-0385, version byte 129), the only format allowed up to 4,096 bytes (SIMD-0296). A signed
 * bunker action carries a 2,528-byte proof, so it needs one. Layout:
 *
 *   129 | header (3 x u8) | config mask u32 LE | blockhash (32) | numInstructions u8 | numAddresses u8 | addresses
 *   | config values (4 bytes per mask bit) | instruction headers (program u8, accounts u8, dataLen u16 LE)
 *   | instruction payloads (account indexes, data) | signatures (64 each, no length prefix)
 *
 * Signatures sign every byte before them. Compute limits go in the config values (bit 2: compute units, bit 3:
 * loaded accounts data size); v1 ignores ComputeBudget instructions and reads an unset limit as 0.
 */
import { createPrivateKey, sign } from "node:crypto";
import { PublicKey, Transaction } from "@solana/web3.js";

export const V1 = 129;
export const MAX_BYTES = 4096;

const u32 = (n) => {
  const b = Buffer.alloc(4);
  b.writeUInt32LE(n);
  return b;
};

export function v1Message(ixs, feePayer, blockhash, { computeUnits = 400_000, loadedBytes = 4 << 20 } = {}) {
  const msg = new Transaction({ feePayer, recentBlockhash: blockhash }).add(...ixs).compileMessage();
  if (msg.accountKeys.length > 64) throw new Error("v1 takes at most 64 accounts");
  const headers = [];
  const payloads = [];
  msg.instructions.forEach((ix, i) => {
    const data = Buffer.from(ixs[i].data);
    const h = Buffer.alloc(4);
    h[0] = ix.programIdIndex;
    h[1] = ix.accounts.length;
    h.writeUInt16LE(data.length, 2);
    headers.push(h);
    payloads.push(Buffer.from(ix.accounts), data);
  });
  return Buffer.concat([
    Buffer.from([V1, msg.header.numRequiredSignatures, msg.header.numReadonlySignedAccounts, msg.header.numReadonlyUnsignedAccounts]),
    u32(0b1100),
    new PublicKey(msg.recentBlockhash).toBuffer(),
    Buffer.from([msg.instructions.length, msg.accountKeys.length]),
    ...msg.accountKeys.map((k) => k.toBuffer()),
    u32(computeUnits),
    u32(loadedBytes),
    ...headers,
    ...payloads,
  ]);
}

function ed25519(message, keypair) {
  const pkcs8 = Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), Buffer.from(keypair.secretKey.subarray(0, 32))]);
  return sign(null, message, createPrivateKey({ key: pkcs8, format: "der", type: "pkcs8" }));
}

/** Sign a v1 transaction; `signers` must cover every required signature, the fee payer first. */
export function v1Wire(ixs, signers, blockhash, config) {
  const message = v1Message(ixs, signers[0].publicKey, blockhash, config);
  const n = message[1];
  const keysAt = 1 + 3 + 4 + 32 + 2;
  const sigs = [];
  for (let i = 0; i < n; i++) {
    const key = message.subarray(keysAt + 32 * i, keysAt + 32 * (i + 1));
    const kp = signers.find((s) => s.publicKey.toBuffer().equals(key));
    if (!kp) throw new Error(`missing signer ${new PublicKey(key).toBase58()}`);
    sigs.push(ed25519(message, kp));
  }
  const wire = Buffer.concat([message, ...sigs]);
  if (wire.length > MAX_BYTES) throw new Error(`transaction is ${wire.length} bytes, above ${MAX_BYTES}`);
  return wire;
}
