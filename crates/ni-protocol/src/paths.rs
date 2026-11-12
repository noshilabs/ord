// File paths in commit trees, and the content type a file gets from its extension.
//
// Paths are what a page links to (`<a href="about.html">`), so they are kept to characters that need no escaping in a
// URL path. That way the path in a link, in the tree and on the gateway is the same string, with no decoding step for
// two implementations to disagree on.

pub const MAX_PATH_BYTES: usize = 255;
pub const MAX_TREE_ENTRIES: usize = 1000;

/// A tree path: relative, URL-safe characters only, no empty, `.` or `..` segments, at most 255 bytes. Paths are
/// case-sensitive and nothing is rewritten: a path is either canonical already or invalid.
pub fn normalize_path(path: &str) -> Option<&str> {
  let segment_ok = |segment: &str| {
    !segment.is_empty()
      && segment != "."
      && segment != ".."
      && segment
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._~!$&'()*+,;=:@-".contains(&b))
  };
  (!path.is_empty() && path.len() <= MAX_PATH_BYTES && path.split('/').all(segment_ok))
    .then_some(path)
}

const TYPES: &[(&str, &str)] = &[
  ("html", "text/html;charset=utf-8"),
  ("htm", "text/html;charset=utf-8"),
  ("css", "text/css"),
  ("js", "text/javascript"),
  ("mjs", "text/javascript"),
  ("json", "application/json"),
  ("txt", "text/plain;charset=utf-8"),
  ("svg", "image/svg+xml"),
  ("png", "image/png"),
  ("gif", "image/gif"),
  ("jpg", "image/jpeg"),
  ("jpeg", "image/jpeg"),
  ("webp", "image/webp"),
  ("avif", "image/avif"),
  ("ico", "image/x-icon"),
  ("mp3", "audio/mpeg"),
  ("wav", "audio/wav"),
  ("ogg", "audio/ogg"),
  ("mid", "audio/midi"),
  ("midi", "audio/midi"),
  ("woff2", "font/woff2"),
  ("ttf", "font/ttf"),
  ("wasm", "application/wasm"),
];

/// The content type to inscribe a file with, by extension (case-insensitive); `application/octet-stream` for
/// anything else. The text types match ord's own table, so files inscribed by us and by `ord wallet inscribe` look
/// the same.
pub fn content_type_for(path: &str) -> &'static str {
  let name = path.rsplit('/').next().unwrap_or_default();
  let ext = match name.rfind('.') {
    Some(dot) if dot > 0 => name[dot + 1..].to_lowercase(),
    _ => String::new(),
  };
  TYPES
    .iter()
    .find(|(e, _)| *e == ext)
    .map_or("application/octet-stream", |(_, t)| t)
}
