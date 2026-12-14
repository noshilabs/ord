// NI's files: every inscription with a body of its own, by what it is. An inscription says its type itself (ord's
// content type, tag 1), and ord serves it by that type, but lists inscriptions only by number. These tables are
// what "every GIF, newest first" and "how many fonts are there" would otherwise take a walk of the whole chain for:
//
//   NI_FILE_TYPE_IDS  type → its number, given when the type is first seen
//   NI_FILE_TYPES     number → the type, how many files it has, and the newest of them
//   NI_FILES          (type's number, sequence number) → the body's length: a type's files in the order inscribed
//
// A type is kept as it is written, whatever it is: a ROM's, a program's, one nobody has heard of yet. Only its
// spelling is settled (media): no parameters, lowercase, and a type's older names as the one it has now. A content
// type that is no media type at all (RFC 6838: `type/subtype`, 127 letters each at most) is
// `application/octet-stream`, as HTTP reads a body that doesn't say what it is (RFC 9110, 8.3).
//
// Kinds are not kept: a kind is what the type says (kind_of), worked out when it is asked for. So sorting a type
// under another kind, or giving a kind to a new one, is a change to KINDS and never a new index. In order:
//
//   the registry's own families: any `image/…` is an image, and so for audio, video, font and model
//   the `text/…` and `application/…` types sorted by hand, by what they are for: what a page runs or is made of is
//     code (HTML with it), what a program reads is data, what a machine runs is a program (a console's ROM too)
//   how a structured type ends (RFC 6839): `…+json` and `…+xml` are data, `…+zip` an archive
//   any other `text/…` is text, and everything else is `other`
//
// One kind is not a type: `op`, a protocol's message (a token's mint, a name, a site's version). Most inscriptions
// are these, and nobody takes one to use in a page, so they are kept off the text and data shelves (is_op), under
// a type of their own that no inscription can say.
//
// An inscription with a delegate has no body of its own, so it is not a file: the one it points at is, once. Nothing
// here is protocol: it is an index of what ord already keeps, and another index may sort the same files otherwise.

use super::*;

define_table! { NI_FILE_TYPE_IDS, &str, u32 }
define_table! { NI_FILE_TYPES, u32, (&str, u64, u32) }
define_table! { NI_FILES, (u32, u32), u32 }

/// What a file is for, as the explorer shelves it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
  Image,
  Code,
  Font,
  Audio,
  Video,
  Model,
  Document,
  Archive,
  Program,
  Text,
  Data,
  Op,
  Other,
}

impl FileKind {
  /// Each kind with its name, as it is written and as it is asked for, in the order they are listed.
  const ALL: [(Self, &'static str); 13] = [
    (Self::Image, "image"),
    (Self::Code, "code"),
    (Self::Font, "font"),
    (Self::Audio, "audio"),
    (Self::Video, "video"),
    (Self::Model, "model"),
    (Self::Document, "document"),
    (Self::Archive, "archive"),
    (Self::Program, "program"),
    (Self::Text, "text"),
    (Self::Data, "data"),
    (Self::Op, "op"),
    (Self::Other, "other"),
  ];
}

/// The type of a body that doesn't say one.
const UNSAID: &str = "application/octet-stream";

/// The type a protocol's messages are kept under: no media type, so no inscription says it.
const OP: &str = "op";

/// How many of a kind's types its shelf names: the fullest.
const SHELF_TYPES: usize = 12;

/// The kinds of types, the first that fits: a type by its name, or every type that begins so when the name ends in
/// `/` or `.`.
const KINDS: &[(&str, FileKind)] = &[
  ("image/", FileKind::Image),
  ("audio/", FileKind::Audio),
  ("video/", FileKind::Video),
  ("font/", FileKind::Font),
  ("model/", FileKind::Model),
  ("text/javascript", FileKind::Code),
  ("text/css", FileKind::Code),
  ("text/html", FileKind::Code),
  ("application/xhtml+xml", FileKind::Code),
  ("application/wasm", FileKind::Code),
  ("text/x-python", FileKind::Code),
  ("application/x-sh", FileKind::Code),
  ("application/json", FileKind::Data),
  ("application/cbor", FileKind::Data),
  ("application/yaml", FileKind::Data),
  ("application/toml", FileKind::Data),
  ("application/xml", FileKind::Data),
  ("text/xml", FileKind::Data),
  ("text/csv", FileKind::Data),
  ("application/protobuf", FileKind::Data),
  ("application/vnd.sqlite3", FileKind::Data),
  ("application/pdf", FileKind::Document),
  ("application/epub+zip", FileKind::Document),
  ("application/rtf", FileKind::Document),
  ("application/postscript", FileKind::Document),
  ("application/msword", FileKind::Document),
  ("application/vnd.ms-excel", FileKind::Document),
  ("application/vnd.ms-powerpoint", FileKind::Document),
  (
    "application/vnd.openxmlformats-officedocument.",
    FileKind::Document,
  ),
  ("application/vnd.oasis.opendocument.", FileKind::Document),
  ("application/zip", FileKind::Archive),
  ("application/gzip", FileKind::Archive),
  ("application/zstd", FileKind::Archive),
  ("application/x-tar", FileKind::Archive),
  ("application/x-bzip2", FileKind::Archive),
  ("application/x-xz", FileKind::Archive),
  ("application/x-7z-compressed", FileKind::Archive),
  ("application/vnd.rar", FileKind::Archive),
  (
    "application/vnd.microsoft.portable-executable",
    FileKind::Program,
  ),
  ("application/x-msdownload", FileKind::Program),
  ("application/x-msi", FileKind::Program),
  ("application/x-executable", FileKind::Program),
  ("application/x-elf", FileKind::Program),
  ("application/x-mach-binary", FileKind::Program),
  ("application/x-apple-diskimage", FileKind::Program),
  ("application/java-archive", FileKind::Program),
  ("application/vnd.android.package-archive", FileKind::Program),
  ("text/", FileKind::Text),
];

/// The kinds of the types KINDS doesn't name, by how they end: a structured type's suffix, and a console's ROM as
/// the registry writes it (`application/vnd.nintendo.snes.rom`) and as everyone else does (`application/x-nes-rom`).
const ENDS: &[(&str, FileKind)] = &[
  ("+json", FileKind::Data),
  ("+xml", FileKind::Data),
  ("+cbor", FileKind::Data),
  ("+zip", FileKind::Archive),
  (".rom", FileKind::Program),
  ("-rom", FileKind::Program),
];

/// Other spellings of a type: the names it had before it was registered, or has without ever being.
const ALSO: &[(&str, &str)] = &[
  ("application/javascript", "text/javascript"),
  ("application/x-javascript", "text/javascript"),
  ("image/jpg", "image/jpeg"),
  ("audio/mp3", "audio/mpeg"),
  ("audio/wave", "audio/wav"),
  ("audio/x-wav", "audio/wav"),
  ("application/font-woff", "font/woff"),
  ("application/x-font-ttf", "font/ttf"),
  ("application/x-yaml", "application/yaml"),
  ("text/yaml", "application/yaml"),
  ("application/x-zip-compressed", "application/zip"),
  ("application/x-gzip", "application/gzip"),
  ("application/x-rar-compressed", "application/vnd.rar"),
];

/// A content type as it is kept: no parameters, no space around it, lowercase, under the name it has now. None when
/// it is no media type.
fn media(content_type: &str) -> Option<String> {
  let media = content_type.split(';').next().unwrap_or_default();
  let media = op::trim_space(media).to_ascii_lowercase();
  if let Some((_, now)) = ALSO.iter().find(|(also, _)| *also == media) {
    return Some((*now).into());
  }
  let named = |part: &str| {
    (1..=127).contains(&part.len())
      && part
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b))
  };
  let (family, sub) = media.split_once('/')?;
  (named(family) && named(sub)).then_some(media)
}

fn kind_of(media: &str) -> FileKind {
  if media == OP {
    return FileKind::Op;
  }
  let named = KINDS
    .iter()
    .find(|(name, _)| match name.ends_with(['/', '.']) {
      true => media.starts_with(name),
      false => media == *name,
    });
  named
    .or_else(|| ENDS.iter().find(|(end, _)| media.ends_with(end)))
    .map_or(FileKind::Other, |(_, kind)| *kind)
}

/// Whether an inscription is a protocol's message and not a file to use. Its body is read as NI reads an op's
/// (`text/plain` or JSON, decoded, at most 1 MiB), and it is one when that is a name and nothing else (`mine.ltc`,
/// and the names of others: `1.bitmap`), or a JSON object with a text `p`: the mark BRC-20 began and every protocol
/// since has kept (`{"p":"ltc-20","op":"mint",…}`, and NI's own).
fn is_op(inscription: &Inscription, media: &str) -> bool {
  if media != "text/plain" && media != "application/json" {
    return false;
  }
  let encoding = inscription.content_encoding();
  let Some(body) = inscription
    .body()
    .and_then(|body| ni_protocol::decode_body(body, encoding.as_ref().map(|e| e.as_bytes())))
  else {
    return false;
  };
  let name = || {
    media == "text/plain"
      && std::str::from_utf8(&body).is_ok_and(|text| ni_protocol::normalize_name(text).is_some())
  };
  let marked = || {
    serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&body)
      .is_ok_and(|object| object.get("p").is_some_and(serde_json::Value::is_string))
  };
  name() || marked()
}

/// What `?type=` asks for: nothing (every file), a kind (`image`: all its types), or a type (`image/gif`, spelled as
/// loosely as an inscription may). None for anything else.
#[derive(Debug, PartialEq)]
pub enum FileTypes {
  All,
  Kind(FileKind),
  Type(String),
}

impl FileTypes {
  pub fn parse(text: Option<&str>) -> Option<Self> {
    let Some(text) = text else {
      return Some(Self::All);
    };
    match FileKind::ALL.iter().find(|(_, name)| *name == text) {
      Some((kind, _)) => Some(Self::Kind(*kind)),
      None => media(text).map(Self::Type),
    }
  }

  fn has(&self, media: &str) -> bool {
    match self {
      Self::All => true,
      Self::Kind(kind) => kind_of(media) == *kind,
      Self::Type(asked) => asked == media,
    }
  }
}

#[derive(Debug, PartialEq, Serialize)]
pub struct FileEntry {
  pub id: InscriptionId,
  pub number: i32,
  pub height: u32,
  pub time: u32,
  #[serde(rename = "type")]
  pub media: String,
  pub kind: FileKind,
  /// its body as inscribed: compressed, when it says an encoding
  pub bytes: u32,
}

#[derive(Debug, Serialize)]
pub struct FilePage {
  pub files: Vec<FileEntry>,
  pub more: bool,
}

/// A name, as /ni/api/names lists it: the name, its registration, and when.
#[derive(Debug, PartialEq, Serialize)]
pub struct NameEntry {
  pub name: String,
  pub id: InscriptionId,
  pub number: i32,
  pub height: u32,
  pub time: u32,
}

#[derive(Debug, Default, Serialize)]
pub struct NamePage {
  pub names: Vec<NameEntry>,
  pub more: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct FileType {
  #[serde(rename = "type")]
  pub media: String,
  pub count: u64,
}

/// A kind, how many files it has, and the fullest of its types.
#[derive(Debug, PartialEq, Serialize)]
pub struct FileShelf {
  pub kind: FileKind,
  pub count: u64,
  pub types: Vec<FileType>,
}

#[derive(Debug, Serialize)]
pub struct FileShelves {
  pub kinds: Vec<FileShelf>,
}

/// The updater's hook: each of a block's inscriptions that has a body of its own, under its type.
pub(super) fn index_block(
  wtx: &WriteTransaction,
  envelopes: &[(Txid, Vec<ParsedEnvelope>)],
  id_to_sequence_number: &Table<'_, InscriptionIdValue, u32>,
) -> Result {
  if envelopes.is_empty() {
    return Ok(());
  }
  let mut ids = wtx.open_table(NI_FILE_TYPE_IDS)?;
  let mut types = wtx.open_table(NI_FILE_TYPES)?;
  let mut files = wtx.open_table(NI_FILES)?;
  for (txid, envelopes) in envelopes {
    for (i, envelope) in envelopes.iter().enumerate() {
      let inscription = &envelope.payload;
      let (Some(body), Some(content_type), None) = (
        inscription.body(),
        inscription.content_type(),
        inscription.delegate(),
      ) else {
        continue;
      };
      if body.is_empty() {
        continue;
      }
      let id = InscriptionId {
        txid: *txid,
        index: u32::try_from(i).unwrap(),
      };
      let Some(sequence_number) = id_to_sequence_number.get(&id.store())?.map(|v| v.value()) else {
        continue;
      };
      let media = match media(content_type) {
        Some(media) if is_op(inscription, &media) => OP.into(),
        Some(media) => media,
        None => UNSAID.into(),
      };
      let known = ids.get(media.as_str())?.map(|id| id.value());
      let (id, count) = match known {
        Some(id) => (id, types.get(id)?.map_or(0, |of| of.value().1)),
        None => {
          let id = types.last()?.map_or(0, |(id, _)| id.value() + 1);
          ids.insert(media.as_str(), id)?;
          (id, 0)
        }
      };
      // a block's inscriptions come in order, so this one is its type's newest
      types.insert(id, (media.as_str(), count + 1, sequence_number))?;
      files.insert(
        (id, sequence_number),
        u32::try_from(body.len()).unwrap_or(u32::MAX),
      )?;
    }
  }
  Ok(())
}

/// The next file of one type's run, going down: its sequence number and length.
fn step<'a>(
  run: &mut impl Iterator<
    Item = Result<
      (
        redb::AccessGuard<'a, (u32, u32)>,
        redb::AccessGuard<'a, u32>,
      ),
      redb::StorageError,
    >,
  >,
) -> Result<Option<(u32, u32)>> {
  Ok(match run.next() {
    Some(file) => {
      let (key, bytes) = file?;
      Some((key.value().1, bytes.value()))
    }
    None => None,
  })
}

impl Index {
  /// GET /ni/api/files: the files of `types`, newest first, `limit` of them older than `before` (a file's id). Each
  /// type's files are already in order, so a page takes the newest of their heads, again and again, and reads no
  /// file it doesn't return. A type is opened only when its newest file could be the next one: a thousand types
  /// with one old file each cost a page nothing until it reaches them.
  pub fn ni_files(
    &self,
    types: &FileTypes,
    before: Option<&str>,
    limit: usize,
  ) -> Result<Option<Result<FilePage, BadCursor>>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let rtx = self.database.begin_read()?;
    let below = match before {
      None => u32::MAX,
      Some(before) => {
        let known = match op::is_inscription_id(before) {
          true => rtx
            .open_table(INSCRIPTION_ID_TO_SEQUENCE_NUMBER)?
            .get(&before.parse::<InscriptionId>()?.store())?
            .map(|sequence_number| sequence_number.value()),
          false => None,
        };
        match known {
          Some(sequence_number) => sequence_number,
          None => return Ok(Some(Err(BadCursor))),
        }
      }
    };
    let mut page = FilePage {
      files: Vec::new(),
      more: false,
    };
    let (Some(files), Some(named)) = (ni_table(&rtx, NI_FILES)?, ni_table(&rtx, NI_FILE_TYPES)?)
    else {
      return Ok(Some(Ok(page)));
    };
    // the types asked for, each with its newest file, the one with the newest of all last
    let mut waiting = Vec::new();
    for of in named.iter()? {
      let (id, of) = of?;
      let (media, _, newest) = of.value();
      if types.has(media) {
        waiting.push((newest, id.value(), media.to_string()));
      }
    }
    waiting.sort_unstable();
    let entries = rtx.open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?;
    let mut runs = Vec::new();
    loop {
      let newest = (0..runs.len()).max_by_key(|&i| {
        let ((sequence_number, _), _, _): &((u32, u32), String, _) = &runs[i];
        *sequence_number
      });
      if waiting
        .last()
        .is_some_and(|(could, _, _)| newest.is_none_or(|i| *could > runs[i].0.0))
      {
        let (_, id, media) = waiting.pop().unwrap();
        let mut run = files.range((id, 0)..(id, below))?.rev();
        if let Some(head) = step(&mut run)? {
          runs.push((head, media, run));
        }
        continue;
      }
      let Some(newest) = newest else {
        break;
      };
      if page.files.len() == limit {
        page.more = true;
        break;
      }
      let ((sequence_number, bytes), media, _) = &runs[newest];
      let entry = InscriptionEntry::load(entries.get(sequence_number)?.unwrap().value());
      page.files.push(FileEntry {
        id: entry.id,
        number: entry.inscription_number,
        height: entry.height,
        time: entry.timestamp,
        kind: kind_of(media),
        media: media.clone(),
        bytes: *bytes,
      });
      match step(&mut runs[newest].2)? {
        Some(head) => runs[newest].0 = head,
        None => {
          drop(runs.swap_remove(newest));
        }
      }
    }
    Ok(Some(Ok(page)))
  }

  /// GET /ni/api/names: names, newest first, `limit` of them registered before `before` (a registration's id). The
  /// registrations are NI_OPS' names, in the order they were made: the first of each name, as NI counts them (a name
  /// claimed again later is no registration). A page reads only the ops it passes, and the names are nine ops in ten.
  pub fn ni_names(
    &self,
    before: Option<&str>,
    limit: usize,
  ) -> Result<Option<Result<NamePage, BadCursor>>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let rtx = self.database.begin_read()?;
    let below = match before {
      None => u32::MAX,
      Some(before) => {
        let known = match op::is_inscription_id(before) {
          true => rtx
            .open_table(INSCRIPTION_ID_TO_SEQUENCE_NUMBER)?
            .get(&before.parse::<InscriptionId>()?.store())?
            .map(|sequence_number| sequence_number.value()),
          false => None,
        };
        match known {
          Some(sequence_number) => sequence_number,
          None => return Ok(Some(Err(BadCursor))),
        }
      }
    };
    let mut page = NamePage::default();
    let Some(ops) = ni_table(&rtx, NI_OPS)? else {
      return Ok(Some(Ok(page)));
    };
    let entries = rtx.open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?;
    for op in ops.range(..below)?.rev() {
      let (sequence_number, value) = op?;
      let (code, height) = value.value();
      if code != kind::NAME {
        continue;
      }
      if page.names.len() == limit {
        page.more = true;
        break;
      }
      let entry = InscriptionEntry::load(entries.get(sequence_number.value())?.unwrap().value());
      let (id, number, time) = (entry.id, entry.inscription_number, entry.timestamp);
      // the name as its registration says it (from the op cache, or the node)
      let Some(Op::Name { name }) = self.ni_inscription(entry)?.op.as_deref().cloned() else {
        continue;
      };
      page.names.push(NameEntry {
        name,
        id,
        number,
        height,
        time,
      });
    }
    Ok(Some(Ok(page)))
  }

  /// GET /ni/api/files/types: each kind that has files, in the kinds' order: how many, and its SHELF_TYPES fullest
  /// types (of two as full, the one first in the alphabet).
  pub fn ni_file_types(&self) -> Result<Option<FileShelves>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let rtx = self.database.begin_read()?;
    let mut kinds = FileKind::ALL
      .iter()
      .map(|(kind, _)| FileShelf {
        kind: *kind,
        count: 0,
        types: Vec::new(),
      })
      .collect::<Vec<FileShelf>>();
    if let Some(named) = ni_table(&rtx, NI_FILE_TYPES)? {
      for of in named.iter()? {
        let of = of?.1;
        let (media, count, _) = of.value();
        let kind = kind_of(media);
        let shelf = kinds.iter_mut().find(|shelf| shelf.kind == kind).unwrap();
        shelf.count += count;
        shelf.types.push(FileType {
          media: media.into(),
          count,
        });
        shelf
          .types
          .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.media.cmp(&b.media)));
        shelf.types.truncate(SHELF_TYPES);
      }
    }
    kinds.retain(|shelf| shelf.count > 0);
    Ok(Some(FileShelves { kinds }))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_type_is_kept_as_loosely_as_it_is_written() {
    for (written, kept) in [
      ("image/png", Some("image/png")),
      ("IMAGE/PNG", Some("image/png")),
      (" image/gif ; x=1", Some("image/gif")),
      ("text/html;charset=utf-8", Some("text/html")),
      ("application/javascript", Some("text/javascript")),
      ("application/x-javascript", Some("text/javascript")),
      ("image/jpg", Some("image/jpeg")),
      ("audio/ogg;codecs=opus", Some("audio/ogg")),
      ("application/x-nes-rom", Some("application/x-nes-rom")),
      (
        "application/vnd.nobody.has-heard_of+it",
        Some("application/vnd.nobody.has-heard_of+it"),
      ),
      ("image/", None),
      ("/png", None),
      ("image", None),
      ("image/a b", None),
      ("image/a/b", None),
      ("", None),
    ] {
      assert_eq!(media(written).as_deref(), kept, "{written}");
    }
    assert!(media(&format!("a/{}", "b".repeat(127))).is_some());
    assert!(media(&format!("a/{}", "b".repeat(128))).is_none());
    for (also, now) in ALSO {
      assert_eq!(media(now).as_deref(), Some(*now), "{also}");
    }
  }

  #[test]
  fn a_type_says_its_kind() {
    for (media, kind) in [
      ("image/png", FileKind::Image),
      ("image/svg+xml", FileKind::Image),
      ("image/bmp", FileKind::Image),
      ("audio/midi", FileKind::Audio),
      ("model/gltf+json", FileKind::Model),
      ("font/woff2", FileKind::Font),
      ("text/html", FileKind::Code),
      ("application/wasm", FileKind::Code),
      ("text/plain", FileKind::Text),
      ("text/vtt", FileKind::Text),
      ("text/csv", FileKind::Data),
      ("application/geo+json", FileKind::Data),
      ("application/pdf", FileKind::Document),
      ("application/epub+zip", FileKind::Document),
      (
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        FileKind::Document,
      ),
      ("application/zip", FileKind::Archive),
      ("application/vnd.comicbook+zip", FileKind::Archive),
      ("application/x-msdownload", FileKind::Program),
      ("application/x-nes-rom", FileKind::Program),
      ("application/vnd.nintendo.snes.rom", FileKind::Program),
      ("application/octet-stream", FileKind::Other),
      ("application/x-bittorrent", FileKind::Other),
      (OP, FileKind::Op),
    ] {
      assert_eq!(kind_of(media), kind, "{media}");
    }
    // every type named is one, spelled as it is kept
    for (name, _) in KINDS {
      if !name.ends_with(['/', '.']) {
        assert_eq!(media(name).as_deref(), Some(*name));
      }
    }
    assert_eq!(media(OP), None);
    assert_eq!(kind_of(UNSAID), FileKind::Other);
  }

  #[test]
  fn what_may_be_asked_for() {
    assert_eq!(FileTypes::parse(None), Some(FileTypes::All));
    assert_eq!(
      FileTypes::parse(Some("font")),
      Some(FileTypes::Kind(FileKind::Font))
    );
    assert_eq!(
      FileTypes::parse(Some("image/GIF")),
      Some(FileTypes::Type("image/gif".into()))
    );
    assert_eq!(
      FileTypes::parse(Some("application/x-nes-rom")),
      Some(FileTypes::Type("application/x-nes-rom".into()))
    );
    for text in ["", "Image", "images", "page", "image/"] {
      assert_eq!(FileTypes::parse(Some(text)), None, "{text}");
    }
    for (kind, name) in FileKind::ALL {
      assert_eq!(serde_json::to_value(kind).unwrap(), name);
    }
  }
}
