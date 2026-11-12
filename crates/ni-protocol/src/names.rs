// Name normalization (PROTOCOL.md, Names): two labels, `label.tld`, with any TLD that ICANN hasn't delegated, so a name
// never stands for a real domain; subnames are an open question, so `blog.alice.ltc` is not a v0 name. And the host
// label that gives each name its own origin.

use {sha2::Digest, std::sync::OnceLock};

/// IANA's list of the TLDs in the root zone (data.iana.org/TLD/tlds-alpha-by-domain.txt), pinned: its first line is
/// the version. Every indexer reads the same snapshot, so a TLD ICANN delegates later leaves names already valid alone;
/// only a new protocol version takes a new list.
pub const ICANN_TLDS: &str = include_str!("icann-tlds.txt");

/// Whether ICANN has delegated `tld` (lowercase), as of ICANN_TLDS. The list is uppercase and sorted bytewise.
fn is_icann(tld: &str) -> bool {
  static TLDS: OnceLock<Vec<&str>> = OnceLock::new();
  TLDS
    .get_or_init(|| {
      ICANN_TLDS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect()
    })
    .binary_search(&tld.to_ascii_uppercase().as_str())
    .is_ok()
}

/// What JavaScript's trim() strips (WhiteSpace and LineTerminator), as ni-protocol spells it out.
pub(crate) fn is_space(c: char) -> bool {
  matches!(
    c,
    '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
      ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
  )
}

/// `s` without leading and trailing whitespace, as JavaScript's trim() does: names and content types are trimmed of
/// this, and nothing else.
pub fn trim_space(s: &str) -> &str {
  s.trim_matches(is_space)
}

fn is_label(label: &str) -> bool {
  (1..=63).contains(&label.len())
    && label
      .bytes()
      .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    && !label.starts_with('-')
    && !label.ends_with('-')
}

/// `label.tld`, trimmed and lowercased, with a TLD ICANN hasn't delegated; ASCII only, so look-alikes can't register
/// someone else's name. Punycode labels (`xn--…`) pass as the ASCII they are; they are not decoded.
pub fn normalize_name(text: &str) -> Option<String> {
  let text = trim_space(text);
  // checked before lowercasing: Unicode case mapping folds some non-ASCII letters into ASCII (the Kelvin sign
  // becomes "k"), which would let a look-alike register as someone else's name
  if !text.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
    return None;
  }
  let name = text.to_ascii_lowercase();
  let (label, tld) = name.split_once('.')?;
  (is_label(label) && is_label(tld) && !is_icann(tld)).then_some(name)
}

/// A site host's label, read back: a name, or the hash of one (PROTOCOL.md, Site hosts).
#[derive(Clone, Debug, PartialEq)]
pub enum HostName {
  Name(String),
  /// the base32 of the name's SHA-256, as `site_host` writes it after `h--`
  Hash(String),
}

const BASE32: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
const HASHED: &str = "h--";

/// RFC 4648 base32, lowercase and without padding.
fn base32(bytes: &[u8]) -> String {
  let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
  let (mut buffer, mut bits) = (0u32, 0u32);
  for &byte in bytes {
    buffer = (buffer << 8) | u32::from(byte);
    bits += 8;
    while bits >= 5 {
      bits -= 5;
      out.push(char::from(BASE32[((buffer >> bits) & 31) as usize]));
    }
  }
  if bits > 0 {
    out.push(char::from(BASE32[((buffer << (5 - bits)) & 31) as usize]));
  }
  out
}

/// The host label of a name's own origin (PROTOCOL.md, Site hosts): `maya.ltc` is `maya-ltc`, with exactly one
/// hyphen, so it reads back one way only. A name with a hyphen of its own (punycode included), or one that would pass
/// 63 characters, is `h--` and the base32 of its SHA-256. None for anything that isn't a name.
pub fn site_host(text: &str) -> Option<String> {
  let name = normalize_name(text)?;
  if !name.contains('-') && name.len() <= 63 {
    return Some(name.replace('.', "-"));
  }
  Some(format!(
    "{HASHED}{}",
    base32(&sha2::Sha256::digest(name.as_bytes()))
  ))
}

/// What a site host's label names: `maya-ltc` is maya.ltc, `h--…` a name's hash (looked up by the gateway). None
/// for anything `site_host` doesn't write. Labels are lowercase: a gateway lowercases the Host header first.
pub fn host_name(label: &str) -> Option<HostName> {
  if let Some(hash) = label.strip_prefix(HASHED) {
    return (hash.len() == 52 && hash.bytes().all(|b| BASE32.contains(&b)))
      .then(|| HostName::Hash(hash.into()));
  }
  let name = label.replacen('-', ".", 1);
  (site_host(&name).as_deref() == Some(label)).then_some(HostName::Name(name))
}
