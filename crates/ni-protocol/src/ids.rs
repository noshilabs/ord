// Inscription ids and the same-transaction refs (`i<n>`) that commit trees may use.
//
// An ord id is `<txid>i<index>`: 64 lowercase hex digits, `i`, then the envelope's index in the reveal (a u32 in ord,
// written without leading zeros). A ref `i<n>` is inscription n of the commit's own transaction (PROTOCOL.md, commit).

fn index_fits(digits: &str) -> bool {
  !digits.is_empty()
    && digits.len() <= 10
    && digits.bytes().all(|b| b.is_ascii_digit())
    && (digits == "0" || !digits.starts_with('0'))
    && digits.parse::<u64>().is_ok_and(|n| n <= u32::MAX.into())
}

/// `<txid>i<n>`: 64 lowercase hex digits, `i`, and a u32 without leading zeros.
pub fn is_inscription_id(s: &str) -> bool {
  s.len() > 65
    && s.as_bytes()[..64]
      .iter()
      .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    && s.as_bytes()[64] == b'i'
    && index_fits(&s[65..])
}

fn is_local_ref(s: &str) -> bool {
  s.strip_prefix('i').is_some_and(index_fits)
}

/// An absolute id, or `i<n>`: inscription n of the commit's own transaction.
pub fn is_ref(s: &str) -> bool {
  is_inscription_id(s) || is_local_ref(s)
}

/// The absolute id for a tree value: `i3` in commit `<txid>i0` is `<txid>i3`.
pub fn resolve_ref(reference: &str, commit_id: &str) -> Option<String> {
  if is_inscription_id(reference) {
    return Some(reference.into());
  }
  if !is_local_ref(reference) || !is_inscription_id(commit_id) {
    return None;
  }
  Some(format!("{}{reference}", &commit_id[..64]))
}
