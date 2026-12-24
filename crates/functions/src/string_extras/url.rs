//! `URL_ENCODE`, `URL_DECODE` and `PARSE_URL`.
//!
//! Flink's `UrlEncodeFunction` and `UrlDecodeFunction` call Java's
//! `URLEncoder.encode` and `URLDecoder.decode` with UTF-8, whose
//! documentation gives the rules (the `application/x-www-form-urlencoded`
//! format). Flink's `SqlFunctionUtils.parseUrl` reads the URL with Java's
//! `java.net.URL` and returns one of its parts; racewater takes URLs of a
//! plain form only (see [`parse_url`]), checked against the Java of the
//! pinned Flink image (see [`super::java`]).

use crate::error::EvalError;

/// The digits of upper case hexadecimal.
const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";

/// `URL_ENCODE(s)`: ASCII letters, digits and `.-*_` stay, a space becomes
/// `+`, and every other byte of the UTF-8 text becomes `%XY`, in upper
/// case hexadecimal.
pub(super) fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => {
                out.push(char::from(b));
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(char::from(HEX_DIGITS[usize::from(b >> 4)]));
                out.push(char::from(HEX_DIGITS[usize::from(b & 0xF)]));
            }
        }
    }
    out
}

/// `URL_DECODE(s)`: `+` becomes a space and `%XY` the byte `XY`; each run
/// of such bytes is read as UTF-8, and every other character stays.
///
/// # Errors
///
/// A `%` without two hexadecimal digits after it, where Java's
/// documentation leaves the result to the implementation, and bytes that
/// are not UTF-8, which Java replaces in a way not checked here: neither is
/// checked yet.
pub(super) fn decode(s: &str) -> Result<String, EvalError> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        i += 1;
        match b {
            b'+' => out.push(b' '),
            b'%' => {
                let hex = bytes
                    .get(i..i + 2)
                    .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
                    .and_then(|hex| std::str::from_utf8(hex).ok())
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok());
                let Some(byte) = hex else {
                    return Err(EvalError::not_supported(
                        "URL_DECODE of a % without two hexadecimal digits: what Java does then \
                         is not checked yet",
                    ));
                };
                out.push(byte);
                i += 2;
            }
            other => out.push(other),
        }
    }
    String::from_utf8(out).map_err(|_| {
        EvalError::not_supported(
            "URL_DECODE of bytes that are not UTF-8: what Java puts in their place is not \
             checked yet",
        )
    })
}

/// The parts of a URL, as `java.net.URL` gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Url<'a> {
    /// `http` or `https`.
    pub(super) protocol: &'a str,
    /// What comes between `//` and the path.
    pub(super) authority: &'a str,
    /// What comes before `@` in the authority.
    pub(super) userinfo: Option<&'a str>,
    /// The host, without the user and the port.
    pub(super) host: &'a str,
    /// From the first `/` after the authority to the query or the end; can
    /// be empty.
    pub(super) path: &'a str,
    /// After `?`.
    pub(super) query: Option<&'a str>,
    /// After `#`.
    pub(super) reference: Option<&'a str>,
}

/// The characters a URL racewater reads may have: ASCII letters, digits
/// and the characters RFC 3986 gives a meaning or leaves free.
fn allowed(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?#%".contains(&b)
}

/// The parts of `url` if it has the plain form racewater reads:
/// `http://` or `https://`, an authority `[user@]host[:port]` with a host of
/// ASCII letters, digits, `.` and `-` and a port of 1 to 65535 without
/// leading zeros, then an optional path that starts with `/` and has no
/// `.` or `..` segment, an optional query that is not empty, and an optional
/// reference that is not empty, with no second `?` or `#`. `None` for any
/// other text, which `java.net.URL` may read in ways not checked here.
pub(super) fn parse(url: &str) -> Option<Url<'_>> {
    if !url.bytes().all(allowed) {
        return None;
    }
    let (protocol, rest) = url.split_once("://")?;
    if protocol != "http" && protocol != "https" {
        return None;
    }
    let (authority, tail) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    if authority.contains(['?', '#', '%']) {
        return None;
    }
    let (userinfo, host_port) = match authority.split_once('@') {
        Some((user, host)) => (Some(user), host),
        None => (None, authority),
    };
    if userinfo == Some("") || host_port.contains('@') {
        return None;
    }
    let (host, port) = match host_port.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (host_port, None),
    };
    let host_byte = |b: u8| b.is_ascii_alphanumeric() || b == b'.' || b == b'-';
    if host.is_empty() || !host.bytes().all(host_byte) {
        return None;
    }
    if let Some(port) = port
        && (port.starts_with('0')
            || !(1..=5).contains(&port.len())
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port.parse::<u32>().ok()? > 65535)
    {
        return None;
    }
    let (before, reference) = match tail.split_once('#') {
        Some((before, reference)) => (before, Some(reference)),
        None => (tail, None),
    };
    if reference.is_some_and(|r| r.is_empty() || r.contains(['#', '?'])) {
        return None;
    }
    let (path, query) = match before.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (before, None),
    };
    if query.is_some_and(|q| q.is_empty() || q.contains('?'))
        || path.split('/').any(|s| s == "." || s == "..")
    {
        return None;
    }
    Some(Url {
        protocol,
        authority,
        userinfo,
        host,
        path,
        query,
        reference,
    })
}

/// The part names `PARSE_URL` knows, as `SqlFunctionUtils.parseUrl`
/// compares them: exactly, in upper case.
const PARTS: [&str; 8] = [
    "HOST",
    "PATH",
    "QUERY",
    "REF",
    "PROTOCOL",
    "FILE",
    "AUTHORITY",
    "USERINFO",
];

/// `PARSE_URL(url, part [, key])`: Flink's `SqlFunctionUtils.parseUrl`.
///
/// `NULL` for a part it does not know, and with a key for a part other than
/// `QUERY`, whatever the URL is. Else the part of the URL, or `NULL` if the
/// URL has no such part (no query, reference or user). `FILE` is the path
/// and, if there is one, `?` and the query. With a key, the value of the
/// first `key=value` of the query, up to the next `&`, as Flink finds it
/// with the regular expression `(&|^)key=([^&]*)`.
///
/// # Errors
///
/// A URL outside the form [`parse`] reads, which is not checked yet.
pub(super) fn parse_url(
    url: &str,
    part: &str,
    key: Option<&str>,
) -> Result<Option<String>, EvalError> {
    let known = match key {
        Some(_) => part == "QUERY",
        None => PARTS.contains(&part),
    };
    if !known {
        return Ok(None);
    }
    let Some(parsed) = parse(url) else {
        return Err(EvalError::not_supported(format!(
            "PARSE_URL of {url:?}: racewater reads only plain http and https URLs, and what \
             Java's URL reads in this one is not checked yet"
        )));
    };
    let value = match part {
        "HOST" => Some(parsed.host.to_owned()),
        "PATH" => Some(parsed.path.to_owned()),
        "QUERY" => parsed.query.map(str::to_owned),
        "REF" => parsed.reference.map(str::to_owned),
        "PROTOCOL" => Some(parsed.protocol.to_owned()),
        "FILE" => Some(match parsed.query {
            Some(query) => format!("{}?{query}", parsed.path),
            None => parsed.path.to_owned(),
        }),
        "AUTHORITY" => Some(parsed.authority.to_owned()),
        _ => parsed.userinfo.map(str::to_owned),
    };
    Ok(match key {
        Some(key) => value.and_then(|query| query_value(&query, key)),
        None => value,
    })
}

/// The value of `key` in `query`, as the first match of the regular
/// expression `(&|^)key=([^&]*)` finds it: the leftmost place where
/// `key=` starts the query or follows a `&`. At the start, a `&` first
/// is tried before the start itself, as the regular expression tries its
/// alternatives in order.
fn query_value(query: &str, key: &str) -> Option<String> {
    let mut starts: Vec<usize> = query.match_indices('&').map(|(i, _)| i + 1).collect();
    let at = usize::from(query.starts_with('&'));
    starts.insert(at, 0);
    starts.into_iter().find_map(|start| {
        let rest = query.get(start..)?.strip_prefix(key)?.strip_prefix('=')?;
        Some(rest.split('&').next().unwrap_or_default().to_owned())
    })
}
