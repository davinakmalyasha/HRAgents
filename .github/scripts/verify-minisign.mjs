// Verify a Tauri updater (minisign) signature against the pubkey
// embedded in tauri.conf.json. Pure BigInt Ed25519 — no dependencies.
//
// Minisign framing:
//   pubkey:  base64("Ed" | key_id(8) | pubkey(32)), possibly itself
//            base64-wrapped as a whole two-line minisign pubkey file
//            (the form Tauri embeds in its config).
//   .sig:    base64(alg(2) | key_id(8) | signature(64)) inside the
//            usual two/three-line minisign signature file (also
//            possibly base64-wrapped whole).
// alg "Ed" = pure Ed25519 over the message.
// alg "ED" = legacy minisign: pure Ed25519 over BLAKE2b-512(message).
import { readFileSync } from "node:fs";
import { createHash } from "node:crypto";

const Q = 2n ** 255n - 19n;
const L = 2n ** 252n + 27742317777372353535851937790883648493n;
const D = ((-121665n * modpow(121666n, Q - 2n)) % Q + Q) % Q;
const I = modpow(2n, (Q - 1n) / 4n);

function modpow(base, exp) {
  let result = 1n;
  let b = ((base % Q) + Q) % Q;
  let e = exp;
  while (e > 0n) {
    if (e & 1n) result = (result * b) % Q;
    b = (b * b) % Q;
    e >>= 1n;
  }
  return result;
}

function decodePoint(data) {
  const y = BigInt("0x" + Buffer.from(data.slice(0, 32)).reverse().toString("hex")) & ((1n << 255n) - 1n);
  const signX = (data[31] >> 7) & 1;
  if (y >= Q) throw new Error("point y out of range");
  const u = (y * y - 1n) % Q;
  const v = (D * y * y + 1n) % Q;
  let x = modpow((u * modpow(v, Q - 2n)) % Q, (Q + 3n) / 8n);
  if ((v * x * x - u) % Q !== 0n) x = (x * I) % Q;
  if ((v * x * x - u) % Q !== 0n) throw new Error("point not on curve");
  if (Number(x % 2n) !== signX) x = Q - x;
  return [x, y];
}

function pointAdd([x1, y1], [x2, y2]) {
  const t = (D * x1 * x2 * y1 * y2) % Q;
  const x3 = (((x1 * y2 + x2 * y1) % Q) * modpow(1n + t, Q - 2n)) % Q;
  const y3 = (((y1 * y2 + x1 * x2) % Q) * modpow(1n - t, Q - 2n)) % Q;
  return [x3, y3];
}

function pointMul(point, scalar) {
  let result = [0n, 1n];
  let addend = point;
  let s = scalar;
  while (s > 0n) {
    if (s & 1n) result = pointAdd(result, addend);
    addend = pointAdd(addend, addend);
    s >>= 1n;
  }
  return result;
}

const B = decodePoint(Buffer.from("5866666666666666666666666666666666666666666666666666666666666666", "hex"));

function ed25519Verify(pubkey, message, signature) {
  if (pubkey.length !== 32 || signature.length !== 64) return false;
  const rBytes = signature.subarray(0, 32);
  const s = BigInt("0x" + Buffer.from(signature.subarray(32)).reverse().toString("hex"));
  if (s >= L) return false;
  let rPoint, aPoint;
  try {
    rPoint = decodePoint(rBytes);
    aPoint = decodePoint(pubkey);
  } catch {
    return false;
  }
  // Small-order points ([8]P = identity) make the verification equation
  // forgeable — an identity pubkey accepts a signature of
  // (identity R, S=0) for ANY message. Reject both points outright.
  const isSmallOrder = (point) => {
    const eight = pointMul(point, 8n);
    return eight[0] === 0n && eight[1] === 1n;
  };
  if (isSmallOrder(aPoint) || isSmallOrder(rPoint)) return false;
  const h = BigInt(
    "0x" + Buffer.from(createHash("sha512").update(Buffer.concat([rBytes, pubkey, message])).digest()).reverse().toString("hex"),
  ) % L;
  const left = pointMul(B, s);
  const right = pointAdd(rPoint, pointMul(aPoint, h));
  return left[0] === right[0] && left[1] === right[1];
}

function loadMinisignBytes(path) {
  const text = readFileSync(path, "utf8");
  const lines = text.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  if (lines.length === 1) {
    try {
      const decoded = Buffer.from(lines[0], "base64").toString("utf8");
      const inner = decoded.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
      if (inner.length >= 2) return Buffer.from(inner[1], "base64");
    } catch {
      // fall through to the two-line form below
    }
  }
  if (lines.length < 2) throw new Error(`${path}: expected comment + base64 lines`);
  return Buffer.from(lines[1], "base64");
}

function main() {
  const [, , pubkeyPath, messagePath, signaturePath] = process.argv;
  if (!pubkeyPath || !messagePath || !signaturePath) {
    console.error("usage: verify-minisign.mjs PUBKEY MESSAGE SIGNATURE");
    process.exit(2);
  }
  const pubRaw = loadMinisignBytes(pubkeyPath);
  if (pubRaw.length !== 42 || pubRaw.subarray(0, 2).toString() !== "Ed") {
    console.error("pubkey file is not a minisign public key");
    process.exit(1);
  }
  const keyId = pubRaw.subarray(2, 10);
  const pubkey = pubRaw.subarray(10, 42);
  const sigRaw = loadMinisignBytes(signaturePath);
  if (sigRaw.length !== 74) {
    console.error("signature file has unexpected length");
    process.exit(1);
  }
  const alg = sigRaw.subarray(0, 2).toString();
  if (!sigRaw.subarray(2, 10).equals(keyId)) {
    console.error("signature key id does not match pubkey");
    process.exit(1);
  }
  const signature = sigRaw.subarray(10, 74);
  let message = readFileSync(messagePath);
  if (alg === "ED") {
    message = createHash("blake2b512").update(message).digest();
  } else if (alg !== "Ed") {
    console.error(`unsupported signature algorithm: ${alg}`);
    process.exit(1);
  }
  if (ed25519Verify(pubkey, message, signature)) {
    console.log(`signature OK: ${messagePath}`);
  } else {
    console.error(`signature INVALID: ${messagePath}`);
    process.exit(1);
  }
}

main();
