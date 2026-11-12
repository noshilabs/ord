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
  ("md", "text/markdown;charset=utf-8"),
  ("csv", "text/csv;charset=utf-8"),
  ("xml", "application/xml"),
  ("yaml", "application/yaml"),
  ("yml", "application/yaml"),
  ("toml", "application/toml"),
  ("py", "text/x-python"),
  ("bmp", "image/bmp"),
  ("flac", "audio/flac"),
  ("mp4", "video/mp4"),
  ("webm", "video/webm"),
  ("woff", "font/woff"),
  ("otf", "font/otf"),
  ("glb", "model/gltf-binary"),
  ("gltf", "model/gltf+json"),
  ("pdf", "application/pdf"),
  ("epub", "application/epub+zip"),
  ("zip", "application/zip"),
  ("gz", "application/gzip"),
  ("tar", "application/x-tar"),
  ("7z", "application/x-7z-compressed"),
  ("exe", "application/vnd.microsoft.portable-executable"),
  ("apk", "application/vnd.android.package-archive"),
  ("jar", "application/java-archive"),
  ("nes", "application/x-nes-rom"),
  ("sfc", "application/vnd.nintendo.snes.rom"),
  ("smc", "application/vnd.nintendo.snes.rom"),
  ("gb", "application/x-gameboy-rom"),
  ("gbc", "application/x-gameboy-color-rom"),
  ("gba", "application/x-gba-rom"),
  ("n64", "application/x-n64-rom"),
  ("z64", "application/x-n64-rom"),
  ("nds", "application/vnd.nintendo.nitro.rom"),
  ("gen", "application/x-genesis-rom"),
  ("sms", "application/x-sms-rom"),
  ("gg", "application/x-gamegear-rom"),
];

/// The content type to inscribe a file with, by extension (case-insensitive); `application/octet-stream` for
/// anything else. The text types match ord's own table, so files inscribed by us and by `ord wallet inscribe` look
/// the same. Every other type is the one IANA has registered for the format, or where it has none, the one
/// freedesktop's shared-mime-info gives it (a console's ROM, `application/x-nes-rom`).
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
