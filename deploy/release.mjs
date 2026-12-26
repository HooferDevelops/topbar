// Node built-ins only. Never log the private key or write it to the release directory.
import assert from 'node:assert/strict';
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const [command, dir, tag] = process.argv.slice(2);
const target = 'topbar-windows-x86_64-v1';
const now = Math.floor(Date.now() / 1000);

function publicHex(key) {
    const jwk = createPublicKey(key).export({ format: 'jwk' });
    assert.equal(jwk.crv, 'Ed25519');
    return Buffer.from(jwk.x, 'base64url').toString('hex');
}

function signingKey() {
    const key = createPrivateKey({ key: Buffer.from(process.env.TOPBAR_SIGNING_KEY, 'base64'), format: 'der', type: 'pkcs8' });
    assert.equal(publicHex(key), process.env.TOPBAR_UPDATE_KEY, 'Signing key does not match the key embedded in Topbar');
    return key;
}

function describe(version, issued) {
    assert.match(version, /^(0|[1-9]\d{0,4})\.(0|[1-9]\d{0,4})\.(0|[1-9]\d{0,4})$/);
    assert(version.split('.').every(n => Number(n) <= 65535));
    const exe = readFileSync(join(dir, 'topbar.exe'));
    assert(exe.length > 0 && exe.length <= 64 * 1024 * 1024);
    const sha256 = createHash('sha256').update(exe).digest('hex');
    return { target, version, issued, size: exe.length, sha256 };
}

function publish(key, version) {
    const payload = JSON.stringify(describe(version, now));
    const signature = sign(null, Buffer.from(payload), key).toString('hex');
    writeFileSync(join(dir, 'latest.json'), JSON.stringify({ payload, signature }), { flag: 'wx' });
}

function check(hex, version) {
    assert.match(hex, /^[0-9a-f]{64}$/);
    const key = createPublicKey({ format: 'jwk', key: { kty: 'OKP', crv: 'Ed25519', x: Buffer.from(hex, 'hex').toString('base64url') } });
    const { payload, signature } = JSON.parse(readFileSync(join(dir, 'latest.json'), 'utf8'));
    assert.match(signature, /^[0-9a-f]{128}$/);
    assert(verify(null, Buffer.from(payload), key, Buffer.from(signature, 'hex')), 'Invalid signature');
    const release = JSON.parse(payload);
    assert(Number.isSafeInteger(release.issued) && release.issued <= now + 300 && release.issued >= now - 90 * 86400, 'Invalid release date');
    assert.deepEqual(release, describe(version, release.issued));
    console.log('Verified Topbar', version, 'SHA-256', release.sha256);
}

if (command === 'check-key') {
    signingKey();
    console.log('Signing key matches the release public key.');
} else if (command === 'generate') {
    const { privateKey } = generateKeyPairSync('ed25519');
    const secret = privateKey.export({ type: 'pkcs8', format: 'der' }).toString('base64');
    writeFileSync(dir, secret, { flag: 'wx', mode: 0o600 });
    console.log('TOPBAR_UPDATE_KEY=' + publicHex(privateKey));
} else if (command === 'fixture') {
    const { privateKey } = generateKeyPairSync('ed25519');
    mkdirSync(dir);
    writeFileSync(join(dir, 'topbar.exe'), 'Test data only');
    writeFileSync(join(dir, 'key.txt'), publicHex(privateKey));
    publish(privateKey, '1.2.3');
    check(publicHex(privateKey), '1.2.3');
} else {
    assert.match(tag, /^v\d+\.\d+\.\d+$/);
    const publicKey = process.env.TOPBAR_UPDATE_KEY;
    if (command === 'sign') {
        publish(signingKey(), tag.slice(1));
    } else {
        assert.equal(command, 'verify');
    }
    check(publicKey, tag.slice(1));
}
