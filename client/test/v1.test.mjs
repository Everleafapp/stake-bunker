import { test } from "node:test";
import assert from "node:assert/strict";
import { createPublicKey, verify } from "node:crypto";
import { Keypair, PublicKey, TransactionInstruction } from "@solana/web3.js";
import { v1Wire, V1 } from "../e2e/v1.mjs";

test("v1 layout: version byte, config, header lengths, signatures at the end", () => {
  const payer = Keypair.generate();
  const program = new PublicKey(new Uint8Array(32).fill(3));
  const ix = new TransactionInstruction({ programId: program, keys: [], data: Buffer.alloc(2600, 1) });
  const blockhash = new PublicKey(new Uint8Array(32).fill(7)).toBase58();
  const w = v1Wire([ix], [payer], blockhash, { computeUnits: 300_000, loadedBytes: 1 << 20 });
  assert.equal(w[0], V1);
  assert.deepEqual([...w.subarray(1, 4)], [1, 0, 1]);
  assert.equal(w.readUInt32LE(4), 0b1100);
  assert.equal(w[40], 1); // one instruction
  assert.equal(w[41], 2); // payer, program
  const cfg = 42 + 64;
  assert.equal(w.readUInt32LE(cfg), 300_000);
  assert.equal(w.readUInt32LE(cfg + 4), 1 << 20);
  assert.equal(w.readUInt16LE(cfg + 8 + 2), 2600);
  const signed = w.subarray(0, w.length - 64);
  const spki = Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), payer.publicKey.toBuffer()]);
  assert.ok(verify(null, signed, createPublicKey({ key: spki, format: "der", type: "spki" }), w.subarray(w.length - 64)));
  assert.equal(w.length, cfg + 8 + 4 + 2600 + 64);
});
