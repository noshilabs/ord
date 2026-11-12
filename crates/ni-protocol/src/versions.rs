// Site versions. A site is a root inscription and its `commit` children; version n is the n-th valid commit in ord's
// child order (oldest first), and HEAD is the newest (PROTOCOL.md, commit). Pins pick another version.

use crate::{ids::resolve_ref, op::Op, paths::normalize_path};

/// JavaScript's Number.MAX_SAFE_INTEGER: the largest pin parsePin reads
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// A version pin: `@n` or `?v=n`, `@h<height>` or `?h=<height>`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Pin {
  #[default]
  Head,
  Version(u64),
  Height(u64),
}

/// parsePin: anything that is not a pin, zero included, is Head.
pub fn parse_pin(text: &str) -> Pin {
  let (height, digits) = if let Some(rest) = text.strip_prefix('@') {
    match rest.strip_prefix('h') {
      Some(digits) => (true, digits),
      None => (false, rest),
    }
  } else if let Some(digits) = text.strip_prefix("?v=") {
    (false, digits)
  } else if let Some(digits) = text.strip_prefix("?h=") {
    (true, digits)
  } else {
    return Pin::Head;
  };
  if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
    return Pin::Head;
  }
  match digits.parse::<u64>() {
    Ok(n) if n <= MAX_SAFE_INTEGER && height => Pin::Height(n),
    Ok(n) if n <= MAX_SAFE_INTEGER => Pin::Version(n),
    _ => Pin::Head,
  }
}

/// A site version: the `number`-th valid commit child of the root.
pub struct SiteVersion<'a, T> {
  pub child: &'a T,
  pub number: u64,
}

impl<T> Clone for SiteVersion<'_, T> {
  fn clone(&self) -> Self {
    Self {
      child: self.child,
      number: self.number,
    }
  }
}

/// listVersions: the commits among a root's children, in ord's order.
pub fn list_versions<'a, T>(
  children: &'a [T],
  op: impl Fn(&T) -> Option<&Op>,
) -> Vec<SiteVersion<'a, T>> {
  children
    .iter()
    .filter(|child| matches!(op(child), Some(Op::Commit { .. })))
    .zip(1..)
    .map(|(child, number)| SiteVersion { child, number })
    .collect()
}

/// selectVersion: HEAD, version v, or the newest commit at or below height h.
pub fn select_version<'a, T>(
  versions: &[SiteVersion<'a, T>],
  pin: Pin,
  height: impl Fn(&T) -> u32,
) -> Option<SiteVersion<'a, T>> {
  match pin {
    Pin::Head => versions.last().cloned(),
    Pin::Version(v) => versions
      .get(usize::try_from(v).ok()?.checked_sub(1)?)
      .cloned(),
    Pin::Height(h) => versions
      .iter()
      .rev()
      .find(|version| u64::from(height(version.child)) <= h)
      .cloned(),
  }
}

/// filePath: the inscription that serves `path` in a commit; '' and paths ending in '/' are index.html.
pub fn file_path(op: &Op, commit_id: &str, path: &str) -> Option<String> {
  let Op::Commit { tree, .. } = op else {
    return None;
  };
  let path = if path.is_empty() || path.ends_with('/') {
    format!("{path}index.html")
  } else {
    path.into()
  };
  resolve_ref(tree.get(normalize_path(&path)?)?, commit_id)
}
