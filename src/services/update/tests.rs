use super::*;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};

const NOW: i64 = 1_800_000_000;
const FILE: &[u8] = b"sample release";

fn encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sample() -> Value {
    json!({
        "target": TARGET, "version": "1.10.0", "issued": NOW, "size": FILE.len(),
        "sha256": encode(digest::digest(&digest::SHA256, FILE).as_ref())
    })
}

fn signed(value: &Value) -> (Vec<u8>, [u8; 32]) {
    let key = Ed25519KeyPair::from_seed_unchecked(&[42; 32]).unwrap();
    let payload = value.to_string();
    let signature = encode(key.sign(payload.as_bytes()).as_ref());
    (json!({ "payload": payload, "signature": signature }).to_string().into_bytes(), key.public_key().as_ref().try_into().unwrap())
}

#[test]
fn origin_is_only_a_hostname() {
    feed().unwrap();
    assert!(valid_host("updates.example.org"));
    for invalid in ["", "example.org/elsewhere", "evil.test@real.test", "http://example.org", "example.org:80", "a..b", "a.-b", "a.b?x", "a.b\n"] {
        assert!(!valid_host(invalid));
    }
}

#[test]
fn only_newer_stable_versions() {
    let (bytes, key) = signed(&sample());
    let release = Release::verify(&bytes, &key, "1.9.2", NOW).unwrap().unwrap();
    assert!(release.check_file(FILE).is_ok());
    assert!(release.check_file(b"Sample release").is_err());
    assert!(release.check_file(b"sample").is_err());
    assert!(Release::verify(&bytes, &key, "1.10.0", NOW).unwrap().is_none());
    assert!(Release::verify(&bytes, &key, "2.0.0", NOW).is_err());
    for bad in ["1.0", "1.0.0.1", "1.0.0-rc", "v1.0.0", "01.0.0", "1.+2.0", "1.65536.1", "1.0.2/.."] {
        assert!(version(bad).is_err());
    }
}

#[test]
fn rejects_forgery_and_invalid_metadata() {
    let (bytes, key) = signed(&sample());
    let verify = |data: &[u8]| Release::verify(data, &key, "1.0.0", NOW);
    assert!(Release::verify(&bytes, &[7; 32], "1.0.0", NOW).is_err());
    let changed = String::from_utf8(bytes).unwrap().replace("1.10.0", "1.10.1");
    assert!(verify(changed.as_bytes()).is_err());
    assert!(verify(b"{}").is_err());
    for (field, value) in [
        ("target", json!("other")),
        ("url", json!("https://example.org")),
        ("issued", json!(NOW - MAX_AGE - 1)),
        ("issued", json!(NOW + 301)),
        ("size", json!(0)),
        ("size", json!(MAX_SIZE + 1)),
        ("sha256", json!("z".repeat(64))),
    ] {
        let mut invalid = sample();
        invalid[field] = value;
        assert!(verify(&signed(&invalid).0).is_err(), "{field}");
    }
}

#[test]
fn signing_tool_works_with_client() {
    let Some(dir) = std::env::var_os("TOPBAR_TEST_FEED") else { return };
    let dir = std::path::Path::new(&dir);
    let key = hex(&std::fs::read_to_string(dir.join("key.txt")).unwrap()).unwrap();
    let manifest = std::fs::read(dir.join("latest.json")).unwrap();
    let release = Release::verify(&manifest, &key, "0.0.0", chrono::Utc::now().timestamp()).unwrap().unwrap();
    release.check_file(&std::fs::read(dir.join("topbar.exe")).unwrap()).unwrap();
}
