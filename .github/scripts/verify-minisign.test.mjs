// Tests for verify-minisign.mjs: RFC 8032 vector, ED (prehashed) variant,
// tamper rejection, and small-order (identity pubkey) forgery rejection.
// Run: node --test .github/scripts/verify-minisign.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { createHash, generateKeyPairSync, sign } from "node:crypto";

const VERIFIER = join(dirname(fileURLToPath(import.meta.url)), "verify-minisign.mjs");
const KEY_ID = Buffer.alloc(8, 0);

function minisignFile(alg, payload) {
  const body = Buffer.concat([Buffer.from(alg, "ascii"), KEY_ID, payload]);
  return `untrusted comment: test\n${body.toString("base64")}\n`;
}

function run(pubkeyFile, message, sigFile) {
  const dir = mkdtempSync(join(tmpdir(), "minisign-test-"));
  const pub = join(dir, "pubkey.txt");
  const msg = join(dir, "message.bin");
  const sig = join(dir, "message.sig");
  writeFileSync(pub, pubkeyFile);
  writeFileSync(msg, message);
  writeFileSync(sig, sigFile);
  const result = spawnSync(process.execPath, [VERIFIER, pub, msg, sig], { encoding: "utf8" });
  return result.status;
}

// RFC 8032 Section 7.1, TEST 1 (empty message).
const RFC_PUBKEY = Buffer.from(
  "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
  "hex",
);
const RFC_SIGNATURE = Buffer.from(
  "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155" +
    "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
  "hex",
);

test("RFC 8032 test vector 1 (pure Ed) verifies", () => {
  const status = run(
    minisignFile("Ed", RFC_PUBKEY),
    Buffer.alloc(0),
    minisignFile("Ed", RFC_SIGNATURE),
  );
  assert.equal(status, 0);
});

test("tampered message is rejected", () => {
  const status = run(
    minisignFile("Ed", RFC_PUBKEY),
    Buffer.from("not empty"),
    minisignFile("Ed", RFC_SIGNATURE),
  );
  assert.equal(status, 1);
});

test("ED (BLAKE2b-512 prehash) verifies and pure mislabelled as ED fails", () => {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const der = publicKey.export({ format: "der", type: "spki" });
  const pubkey = der.subarray(der.length - 32);
  const message = Buffer.from("release artifact bytes");
  const prehash = createHash("blake2b512").update(message).digest();
  const edSig = sign(null, prehash, privateKey);
  assert.equal(
    run(minisignFile("Ed", pubkey), message, minisignFile("ED", edSig)),
    0,
  );
  // Same signature under the pure-Ed algorithm label must fail: the
  // verifier hashes differently, so the equation cannot hold.
  assert.equal(
    run(minisignFile("Ed", pubkey), message, minisignFile("Ed", edSig)),
    1,
  );
});

test("identity pubkey forgery (R=identity, S=0) is rejected", () => {
  const identity = Buffer.concat([Buffer.from([1]), Buffer.alloc(31)]);
  const forged = Buffer.concat([identity, Buffer.alloc(32)]); // R=identity, S=0
  const status = run(
    minisignFile("Ed", identity),
    Buffer.from("anything at all"),
    minisignFile("Ed", forged),
  );
  assert.equal(status, 1);
});

test("wrong key id is rejected", () => {
  const otherKeyId = Buffer.from([1, 0, 0, 0, 0, 0, 0, 0]);
  const body = Buffer.concat([Buffer.from("Ed"), otherKeyId, RFC_SIGNATURE]);
  const sigFile = `untrusted comment: test\n${body.toString("base64")}\n`;
  const status = run(minisignFile("Ed", RFC_PUBKEY), Buffer.alloc(0), sigFile);
  assert.equal(status, 1);
});
