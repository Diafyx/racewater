// Test code: a failure is a panic.
#![allow(clippy::unwrap_used)]

use racewater_sql::types::{MAX_LENGTH, SqlType};

use super::{HashFunction, NAMES, compute, decode, from_base64, hex, integer, sha2, text};
use crate::error::EvalErrorKind;
use crate::expr::Value;

fn string(s: &str) -> Value {
    Value::String(s.to_owned())
}

fn run(function: HashFunction, input: &str) -> String {
    compute(function, &[&string(input)]).unwrap()
}

/// The digests of "" and "abc" from FIPS 180 and RFC 1321.
#[test]
fn hashes_match_the_published_test_vectors() {
    let cases = [
        (
            HashFunction::Md5,
            "d41d8cd98f00b204e9800998ecf8427e",
            "900150983cd24fb0d6963f7d28e17f72",
        ),
        (
            HashFunction::Sha1,
            "da39a3ee5e6b4b0d3255bfef95601890afd80709",
            "a9993e364706816aba3e25717850c26c9cd0d89d",
        ),
        (
            HashFunction::Sha224,
            "d14a028c2a3a2bc9476102bb288234c415a2b01f828ea62ac5b3e42f",
            "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7",
        ),
        (
            HashFunction::Sha256,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            HashFunction::Sha384,
            "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da\
             274edebfe76f65fbd51ad2f14898b95b",
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed\
             8086072ba1e7cc2358baeca134c825a7",
        ),
        (
            HashFunction::Sha512,
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce\
             47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e",
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
        ),
    ];
    for (function, empty, abc) in cases {
        assert_eq!(run(function, ""), empty, "{function}");
        assert_eq!(run(function, "abc"), abc, "{function}");
        let SqlType::Char(length) = function.result_type() else {
            panic!("{function} is not a CHAR");
        };
        assert_eq!(empty.len(), length as usize, "{function}");
    }
}

#[test]
fn sha2_takes_the_hash_of_its_length() {
    for (bits, function) in [
        (224, HashFunction::Sha224),
        (256, HashFunction::Sha256),
        (384, HashFunction::Sha384),
        (512, HashFunction::Sha512),
    ] {
        assert_eq!(sha2(bits, b"abc").unwrap(), run(function, "abc"));
        let call = compute(HashFunction::Sha2, &[&string("abc"), &Value::Integer(bits)]);
        assert_eq!(call.unwrap(), run(function, "abc"));
    }
}

/// A length from a column is Java's algorithm "SHA-" + length: 1 is SHA-1,
/// as Flink printed in the case `hash_sha2_column_lengths`.
#[test]
fn sha2_of_length_1_is_sha1() {
    assert_eq!(sha2(1, b"abc").unwrap(), run(HashFunction::Sha1, "abc"));
    assert_eq!(
        sha2(1, b"1").unwrap(),
        "356a192b7913b04c54574d18c28d46e6395428ab"
    );
}

#[test]
fn sha2_does_not_follow_other_lengths() {
    for bits in [0, 2, 3, 5, 128, 255, 257, 1024, -1, -256] {
        let error = sha2(bits, b"abc").unwrap_err();
        assert_eq!(error.kind(), EvalErrorKind::NotSupported, "{bits}");
        assert_eq!(
            error.message(),
            format!(
                "SHA2 with the length {bits}: Flink asks Java for the algorithm \
                 SHA-{bits}, and what it does then is not recorded yet"
            )
        );
    }
}

#[test]
fn text_is_hashed_as_utf8_with_its_padding() {
    // U+1F600 is F0 9F 98 80 in UTF-8; U+00E9 is C3 A9.
    assert_eq!(run(HashFunction::Hex, "\u{1F600}"), "F09F9880");
    assert_eq!(run(HashFunction::Hex, "\u{e9}a"), "C3A961");
    assert_eq!(
        run(HashFunction::Md5, "\u{1F600}"),
        hex(
            &<md5::Md5 as sha2::Digest>::digest([0xF0, 0x9F, 0x98, 0x80]),
            false
        )
    );
    assert_ne!(run(HashFunction::Md5, "1  "), run(HashFunction::Md5, "1"));
    assert_eq!(run(HashFunction::Hex, "1  "), "312020");
}

#[test]
fn hex_writes_two_digits_a_byte() {
    assert_eq!(hex(&[], true), "");
    assert_eq!(hex(&[0x00, 0x0f, 0xa0, 0xff], true), "000FA0FF");
    assert_eq!(hex(&[0x00, 0x0f, 0xa0, 0xff], false), "000fa0ff");
    assert_eq!(run(HashFunction::Hex, "Hello"), "48656C6C6F");
    assert_eq!(run(HashFunction::Hex, ""), "");
}

/// The examples of RFC 4648, section 10.
#[test]
fn to_base64_pads_with_equals() {
    for (input, encoded) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
        ("\u{1F600}", "8J+YgA=="),
        ("\u{e9}", "w6k="),
        ("\u{3ff}\u{fbff}", "z7/vr78="),
    ] {
        assert_eq!(run(HashFunction::ToBase64, input), encoded, "{input}");
    }
}

#[test]
fn from_base64_reads_what_java_reads() {
    for (input, decoded) in [
        ("", ""),
        ("Zg==", "f"),
        ("Zg", "f"),
        ("Zm8=", "fo"),
        ("Zm8", "fo"),
        ("Zm9v", "foo"),
        ("Zm9vYmFy", "foobar"),
        ("8J+YgA==", "\u{1F600}"),
        ("8J+YgA", "\u{1F600}"),
        ("z7/vr78=", "\u{3ff}\u{fbff}"),
        ("QQ==", "A"),
        // Unused bits set in the last character are ignored, as Flink
        // printed in the case `hash_from_base64_unused_bits`.
        ("QR==", "A"),
        ("QR", "A"),
        ("Qf", "A"),
        ("Zh==", "f"),
        ("Zm9=", "fo"),
        ("Zm9", "fo"),
    ] {
        assert_eq!(from_base64(input.as_bytes()).unwrap(), decoded, "{input}");
        assert_eq!(run(HashFunction::FromBase64, input), decoded, "{input}");
    }
}

#[test]
fn from_base64_fails_the_job_on_what_java_rejects() {
    for (input, why) in [
        (
            "Zm9v!",
            "the input has a character outside the Base64 alphabet",
        ),
        (
            "Zm 9v",
            "the input has a character outside the Base64 alphabet",
        ),
        (
            "Zm9v\n",
            "the input has a character outside the Base64 alphabet",
        ),
        (
            "Zm-_",
            "the input has a character outside the Base64 alphabet",
        ),
        (
            "\u{e9}",
            "the input has a character outside the Base64 alphabet",
        ),
        ("Z", "the last group has only one character"),
        ("Zm9vY", "the last group has only one character"),
        ("Zm9vY===", "the last group has only one character"),
        ("=", "the last group has the wrong number of '=' characters"),
        (
            "Zm9v=",
            "the last group has the wrong number of '=' characters",
        ),
        (
            "Zg=",
            "the last group has the wrong number of '=' characters",
        ),
        (
            "Zg=A",
            "the last group has the wrong number of '=' characters",
        ),
    ] {
        let error = from_base64(input.as_bytes()).unwrap_err();
        assert_eq!(error.kind(), EvalErrorKind::JobFails, "{input}");
        assert_eq!(error.message(), format!("FROM_BASE64: {why}"), "{input}");
    }
}

#[test]
fn from_base64_does_not_follow_what_java_leaves_open() {
    for (input, what) in [
        ("Zg==Zg==", "more after the padding"),
        ("Zm8==", "more after the padding"),
        ("Zg===", "more after the padding"),
        ("/w==", "not UTF-8"),
        ("wyg=", "not UTF-8"),
    ] {
        let error = from_base64(input.as_bytes()).unwrap_err();
        assert_eq!(error.kind(), EvalErrorKind::NotSupported, "{input}");
        assert!(error.message().contains(what), "{input}: {error}");
    }
}

#[test]
fn operands_of_another_kind_read_as_empty() {
    assert_eq!(text(&Value::Integer(1)), "");
    assert_eq!(text(&string("a")), "a");
    assert_eq!(integer(&string("256")), 0);
    assert_eq!(integer(&Value::Integer(256)), 256);
}

#[test]
fn each_function_has_its_name_and_type() {
    for (name, function) in NAMES {
        assert_eq!(function.name(), name);
        assert_eq!(function.to_string(), name);
    }
    assert_eq!(HashFunction::Sha2.result_type(), SqlType::Varchar(128));
    for function in [
        HashFunction::ToBase64,
        HashFunction::FromBase64,
        HashFunction::Hex,
    ] {
        assert_eq!(function.result_type(), SqlType::Varchar(MAX_LENGTH));
    }
}

#[test]
fn decode_fails_the_job_on_what_from_base64_has_not_checked() {
    assert_eq!(decode(b"Zm9v").unwrap(), b"foo");
    for input in [&b"Z"[..], b"Zg==", b"Zm9v!"] {
        let error = decode(input).unwrap_err();
        assert_eq!(error.kind(), EvalErrorKind::JobFails);
        assert!(error.message().starts_with("FROM_BASE64: "), "{error}");
    }
}
