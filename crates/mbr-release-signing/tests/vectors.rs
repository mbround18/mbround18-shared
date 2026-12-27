//! `fixtures/vectors.json`, which `packages/release-signing` reads too, so the two passing
//! means Rust and Node trust the same releases.

#![allow(clippy::unwrap_used, missing_docs)]

use base64::{Engine as _, engine::general_purpose::STANDARD};
use mbr_release_signing::{NAMESPACE, OpenError, is_signed, open_release, sha256};
use serde::Deserialize;

const BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
const END: &str = "-----END SSH SIGNATURE-----";

#[derive(Deserialize)]
struct Vectors {
    signatures: Vec<SignatureCase>,
    releases: Vec<ListCase>,
}

#[derive(Deserialize)]
struct SignatureCase {
    name: String,
    data: String,
    signature: String,
    keys: Vec<String>,
    namespace: String,
    signed: bool,
}

#[derive(Deserialize)]
struct ListCase {
    name: String,
    list: String,
    signature: String,
    repo: String,
    keys: Vec<String>,
    result: String,
}

fn vectors() -> Vectors {
    serde_json::from_str(include_str!("../fixtures/vectors.json")).unwrap()
}

#[test]
fn every_signature_gets_the_recorded_answer() {
    for case in vectors().signatures {
        assert_eq!(
            is_signed(
                case.data.as_bytes(),
                &case.signature,
                &case.keys,
                &case.namespace
            ),
            case.signed,
            "{}",
            case.name
        );
    }
}

#[test]
fn every_list_gets_the_recorded_answer() {
    for case in vectors().releases {
        let result = match open_release(
            case.list.as_bytes(),
            &case.signature,
            &case.repo,
            &case.keys,
        ) {
            Ok(release) => {
                assert_eq!(release.version, "1.2.3");
                assert_eq!(release.date, "2027-01-01");
                assert_eq!(
                    release.files["app.zip"],
                    format!("sha256:{}", "ab".repeat(32))
                );
                "ok"
            }
            Err(OpenError::NotSigned) => "not-signed",
            Err(OpenError::NotARelease) => "not-a-release",
            Err(OpenError::OtherRepo(repo)) => {
                assert!(case.list.contains(&repo) && repo != case.repo);
                "other-repo"
            }
        };
        assert_eq!(result, case.result, "{}", case.name);
    }
}

#[test]
fn any_flipped_bit_or_cut_is_refused() {
    let good = &vectors().signatures[0];
    let body: String = good
        .signature
        .replace(BEGIN, "")
        .replace(END, "")
        .split_whitespace()
        .collect();
    let raw = STANDARD.decode(body).unwrap();
    let check = |bytes: &[u8]| {
        let armored = format!("{BEGIN}\n{}\n{END}\n", STANDARD.encode(bytes));
        is_signed(good.data.as_bytes(), &armored, &good.keys, NAMESPACE)
    };
    assert!(check(&raw));
    for at in 0..raw.len() {
        for bit in 0..8 {
            let mut bad = raw.clone();
            bad[at] ^= 1 << bit;
            assert!(!check(&bad), "bit {bit} of byte {at}");
        }
        assert!(!check(&raw[..at]), "cut at {at}");
    }
    // The text as well, wherever it is cut. Only the last line break can go.
    for at in 0..good.signature.len() - 1 {
        assert!(
            !is_signed(
                good.data.as_bytes(),
                &good.signature[..at],
                &good.keys,
                NAMESPACE
            ),
            "armor cut at {at}"
        );
    }
}

#[test]
fn a_digest_is_written_as_the_list_writes_it() {
    assert_eq!(
        sha256(b"abc"),
        "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
