// Name normalization (PROTOCOL.md, Names): two labels, `label.tld`, with any TLD that ICANN hasn't delegated, so a name
// never stands for a real domain; subnames are an open question, so `blog.alice.ltc` is not a v0 name. A label is any
// text without spaces, as ordinals' other names are (`.sats`, `.lits`): letters of any script and emoji included. And
// the host label that gives each name its own origin.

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

/// The most a name may be, in UTF-8 bytes: a DNS name's limit, so an index's keys stay small.
pub const NAME_MAX: usize = 255;

/// What a name may not hold: a space of any kind, a control character, a character that shows nothing or turns the
/// text's direction (so two names never look the same with one hidden inside), the few that mean something in an
/// address (a path, a pin, a query, a fragment, a port, an escape), and markup's quotes and brackets. The zero-width
/// joiner stays: emoji are made of it.
fn is_barred(c: char) -> bool {
  is_space(c)
    || c.is_control()
    || matches!(
      c,
      '\u{180e}' | '\u{200b}' | '\u{2060}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        | '/' | '\\' | '@' | '?' | '#' | ':' | '%' | '"' | '<' | '>' | '`'
    )
}

/// `label.tld`, trimmed and lowercased by Unicode's rules, with a TLD ICANN hasn't delegated. A label is any text
/// without a barred character or a dot: `maya.ltc`, `münchen.ltc`, `😀.ltc`. Look-alikes in other scripts are names
/// of their own, as on `.sats`. Punycode (`xn--…`) is text like any other,
/// not decoded.
pub fn normalize_name(text: &str) -> Option<String> {
  // a character at a time: lowercasing with context (Greek's final sigma) is where implementations part
  let name: String = trim_space(text)
    .chars()
    .flat_map(char::to_lowercase)
    .collect();
  if name.len() > NAME_MAX || name.chars().any(is_barred) {
    return None;
  }
  let (label, tld) = name.split_once('.')?;
  (!label.is_empty() && !tld.is_empty() && !tld.contains('.') && !is_icann(tld)).then_some(name)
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
/// hyphen, so it reads back one way only. A name of anything but a–z and 0–9 (a hyphen of its own, punycode, another
/// script, an emoji), or one that would pass 63 characters, is `h--` and the base32 of its SHA-256. None for anything
/// that isn't a name.
pub fn site_host(text: &str) -> Option<String> {
  let name = normalize_name(text)?;
  let plain = name
    .bytes()
    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.');
  if plain && name.len() <= 63 {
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
