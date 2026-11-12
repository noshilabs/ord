// The ops (`name`, `set`, `commit`, `ring`, and a guestbook's `sign` and `guestbook`), parsed from inscription bodies
// and built for the wallet. A name is plain text, the name alone; the others are JSON, read as every implementation
// must (PROTOCOL.md, Envelope). Building checks the same rules field by field and says what is wrong, so whatever the
// wallet can encode, every indexer parses back the same.

use {
  crate::{
    ids::{is_inscription_id, is_ref},
    names::{normalize_name, trim_space},
    paths::{MAX_TREE_ENTRIES, normalize_path},
  },
  serde_json::{Map, Value as Json},
  std::{collections::BTreeMap, fmt},
};

/// The largest op, decoded: 1 MiB. A full commit (1,000 paths) is about a third of that.
pub const MAX_OP_BYTES: usize = 1 << 20;
/// The deepest JSON an op may be; the op object is level 1.
pub const MAX_JSON_DEPTH: usize = 32;
const MAX_RECORDS: usize = 64;
const MAX_RECORD_CHARS: usize = 256;
const MAX_MESSAGE_CHARS: usize = 1024;
const MAX_RINGS: usize = 16;
const MAX_TITLE_CHARS: usize = 128;
const MAX_MEMBERS: usize = 1000;
const MAX_HIDE: usize = 1000;
/// The longest guestbook entry, in characters (code points).
pub const MAX_SIGN_CHARS: usize = 280;

/// Who may sign a site's guestbook, as its owner's newest `guestbook` op says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signers {
  /// anyone, with a name or without (the default)
  Anyone,
  /// only signs that prove a name
  Names,
  /// nobody: the guestbook is closed
  Nobody,
}

impl Signers {
  pub fn as_str(self) -> &'static str {
    match self {
      Self::Anyone => "anyone",
      Self::Names => "names",
      Self::Nobody => "nobody",
    }
  }

  /// Exactly one of the three words, as written: nothing is trimmed or lowercased.
  pub fn parse(text: &str) -> Option<Self> {
    match text {
      "anyone" => Some(Self::Anyone),
      "names" => Some(Self::Names),
      "nobody" => Some(Self::Nobody),
      _ => None,
    }
  }
}

/// A `set` op's records, in the order JavaScript keeps an object's keys: keys that are array indices ("0", "7")
/// first, in numeric order, then the others as written. That is the order ni-protocol's encodeOp writes them in, and
/// encode_op too.
pub type Records = Vec<(String, String)>;

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
  Name {
    name: String,
  },
  Set {
    site: String,
    records: Option<Records>,
  },
  Commit {
    tree: BTreeMap<String, String>,
    parent: Option<String>,
    message: Option<String>,
    rings: Option<Vec<String>>,
  },
  Ring {
    title: String,
    members: Vec<String>,
  },
  Sign {
    site: String,
    name: Option<String>,
    message: String,
  },
  Guestbook {
    hide: Option<Vec<String>>,
    signers: Option<Signers>,
  },
}

/// Why an op can't be built: the field and the rule, in ni-protocol's words.
#[derive(Clone, Debug, PartialEq)]
pub struct OpError(pub String);

impl fmt::Display for OpError {
  fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
    f.write_str(&self.0)
  }
}

impl std::error::Error for OpError {}

fn fail<T>(message: impl Into<String>) -> Result<T, OpError> {
  Err(OpError(message.into()))
}

/// The metaprotocol of NI's ops (ord's tag 7).
pub const METAPROTOCOL: &str = "ni";

impl Op {
  /// `name`, `set`, `commit`, `ring`, `sign` or `guestbook`.
  pub fn kind(&self) -> &'static str {
    match self {
      Self::Name { .. } => "name",
      Self::Set { .. } => "set",
      Self::Commit { .. } => "commit",
      Self::Ring { .. } => "ring",
      Self::Sign { .. } => "sign",
      Self::Guestbook { .. } => "guestbook",
    }
  }

  /// The content type the wallet inscribes it with: plain text for a name, JSON for the others.
  pub fn content_type(&self) -> &'static str {
    match self {
      Self::Name { .. } => "text/plain;charset=utf-8",
      _ => "application/json",
    }
  }

  /// The metaprotocol (ord's tag 7) the wallet inscribes it with: `ni` on every op, so ord lists it as one and an
  /// indexer can skip the rest without parsing JSON. None for a name: a name is a plain-text inscription, like
  /// `.sats` and `.lits` names. Reading never asks for the tag: an op without it counts the same.
  pub fn metaprotocol(&self) -> Option<&'static str> {
    match self {
      Self::Name { .. } => None,
      _ => Some(METAPROTOCOL),
    }
  }

  /// The op as parseOp returns it: `p`, `op`, then the fields that are present.
  pub fn to_json(&self) -> Json {
    let mut out = Map::new();
    out.insert("p".into(), "ni".into());
    out.insert("op".into(), self.kind().into());
    let mut put = |key: &str, value: Json| {
      out.insert(key.into(), value);
    };
    match self {
      Self::Name { name } => put("name", name.as_str().into()),
      Self::Set { site, records } => {
        put("site", site.as_str().into());
        if let Some(records) = records {
          let records = records
            .iter()
            .map(|(key, value)| (key.clone(), Json::from(value.as_str())))
            .collect();
          put("records", Json::Object(records));
        }
      }
      Self::Commit {
        tree,
        parent,
        message,
        rings,
      } => {
        let tree = tree
          .iter()
          .map(|(path, reference)| (path.clone(), Json::from(reference.as_str())))
          .collect();
        put("tree", Json::Object(tree));
        if let Some(parent) = parent {
          put("parent", parent.as_str().into());
        }
        if let Some(message) = message {
          put("message", message.as_str().into());
        }
        if let Some(rings) = rings {
          put("rings", rings.clone().into());
        }
      }
      Self::Ring { title, members } => {
        put("title", title.as_str().into());
        put("members", members.clone().into());
      }
      Self::Sign {
        site,
        name,
        message,
      } => {
        put("site", site.as_str().into());
        if let Some(name) = name {
          put("name", name.as_str().into());
        }
        put("message", message.as_str().into());
      }
      Self::Guestbook { hide, signers } => {
        if let Some(hide) = hide {
          put("hide", hide.clone().into());
        }
        if let Some(signers) = signers {
          put("signers", signers.as_str().into());
        }
      }
    }
    Json::Object(out)
  }

  /// Roughly the bytes the op holds, so a cache of parsed ops can keep to a budget: its strings, plus what a map or
  /// list spends on each of them.
  pub fn weight(&self) -> usize {
    fn pairs<'a>(pairs: impl Iterator<Item = (&'a String, &'a String)>) -> usize {
      pairs.map(|(k, v)| k.len() + v.len() + 64).sum()
    }
    fn strings(list: &[String]) -> usize {
      list.iter().map(|s| s.len() + 32).sum()
    }
    match self {
      Self::Name { name } => name.len(),
      Self::Set { site, records } => {
        site.len()
          + records
            .as_ref()
            .map_or(0, |records| pairs(records.iter().map(|(k, v)| (k, v))))
      }
      Self::Commit {
        tree,
        parent,
        message,
        rings,
      } => {
        pairs(tree.iter())
          + parent.as_ref().map_or(0, String::len)
          + message.as_ref().map_or(0, String::len)
          + rings.as_deref().map_or(0, strings)
      }
      Self::Ring { title, members } => title.len() + strings(members),
      Self::Sign {
        site,
        name,
        message,
      } => site.len() + name.as_ref().map_or(0, String::len) + message.len(),
      Self::Guestbook { hide, .. } => hide.as_deref().map_or(0, strings),
    }
  }

  /// The op with every field checked and normalized, as ni-protocol's builders leave it, or the first rule it breaks.
  pub fn checked(&self) -> Result<Op, OpError> {
    Ok(match self {
      Self::Name { name } => Self::Name {
        name: check_name(name)?,
      },
      Self::Set { site, records } => Self::Set {
        site: check_id(site, "site")?,
        records: records.as_ref().map(check_records).transpose()?,
      },
      Self::Commit {
        tree,
        parent,
        message,
        rings,
      } => Self::Commit {
        tree: check_tree(tree)?,
        parent: parent
          .as_deref()
          .map(|p| check_id(p, "parent"))
          .transpose()?,
        message: message
          .as_deref()
          .map(|m| check_text(m, "message", 0, MAX_MESSAGE_CHARS))
          .transpose()?,
        rings: rings.as_deref().map(check_rings).transpose()?,
      },
      Self::Ring { title, members } => Self::Ring {
        title: check_text(title, "title", 1, MAX_TITLE_CHARS)?,
        members: check_members(members)?,
      },
      Self::Sign {
        site,
        name,
        message,
      } => Self::Sign {
        site: check_id(site, "site")?,
        name: name.as_deref().map(check_name).transpose()?,
        message: check_sign_message(message)?,
      },
      Self::Guestbook { hide, signers } => Self::Guestbook {
        hide: hide.as_deref().map(check_hide).transpose()?,
        signers: *signers,
      },
    })
  }
}

// --- building ---

fn check_name(name: &str) -> Result<String, OpError> {
  normalize_name(name).map_or_else(
    || {
      fail(format!(
        "\"{name}\" is not a valid name (label.tld, not an ICANN TLD)"
      ))
    },
    Ok,
  )
}

fn check_id(id: &str, what: &str) -> Result<String, OpError> {
  if !is_inscription_id(id) {
    return fail(format!("{what} must be an inscription id (<txid>i<n>)"));
  }
  Ok(id.into())
}

// Lengths count code points, as JavaScript's `for … of` does, so every implementation draws the line in one place
fn check_text(text: &str, what: &str, min: usize, max: usize) -> Result<String, OpError> {
  if !(min..=max).contains(&text.chars().count()) {
    return fail(format!("{what} must be {min}–{max} characters"));
  }
  Ok(text.into())
}

fn check_count(len: usize, what: &str, max: usize) -> Result<(), OpError> {
  if len > max {
    return fail(format!("{what} has more than {max} entries"));
  }
  Ok(())
}

fn is_record_key(key: &str) -> bool {
  (1..=32).contains(&key.len())
    && key
      .bytes()
      .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// JavaScript's array indices: the canonical decimal form of 0 to 2³² − 2. An object lists them first.
fn array_index(key: &str) -> Option<u32> {
  let canonical = !key.is_empty()
    && key.len() <= 10
    && key.bytes().all(|b| b.is_ascii_digit())
    && (key == "0" || !key.starts_with('0'));
  key
    .parse::<u64>()
    .ok()
    .filter(|n| canonical && *n < u64::from(u32::MAX))
    .map(|n| n as u32)
}

/// Records in JavaScript's object order: a repeated key keeps its first place and its last value, as an assignment
/// does, and array indices come first, in numeric order.
fn js_order(records: &[(String, String)]) -> Records {
  let mut out: Records = Vec::with_capacity(records.len());
  for (key, value) in records {
    match out.iter_mut().find(|(k, _)| k == key) {
      Some(entry) => entry.1 = value.clone(),
      None => out.push((key.clone(), value.clone())),
    }
  }
  let (mut indices, rest): (Records, Records) = out
    .into_iter()
    .partition(|(key, _)| array_index(key).is_some());
  indices.sort_by_key(|(key, _)| array_index(key));
  indices.extend(rest);
  indices
}

fn check_records(records: &Records) -> Result<Records, OpError> {
  let records = js_order(records);
  if records.len() > MAX_RECORDS {
    return fail(format!("records has more than {MAX_RECORDS} keys"));
  }
  for (key, value) in &records {
    if !is_record_key(key) {
      return fail(format!(
        "record key \"{key}\" must match /^[a-z0-9_-]{{1,32}}$/"
      ));
    }
    check_text(value, &format!("records.{key}"), 0, MAX_RECORD_CHARS)?;
  }
  Ok(records)
}

fn check_tree(tree: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, OpError> {
  if !(1..=MAX_TREE_ENTRIES).contains(&tree.len()) {
    return fail(format!("tree must have 1–{MAX_TREE_ENTRIES} entries"));
  }
  for (path, reference) in tree {
    if normalize_path(path).is_none() {
      return fail(format!("\"{path}\" is not a valid path"));
    }
    if !is_ref(reference) {
      return fail(format!(
        "tree[\"{path}\"] must be an inscription id or i<n>"
      ));
    }
  }
  Ok(tree.clone())
}

fn check_rings(rings: &[String]) -> Result<Vec<String>, OpError> {
  check_count(rings.len(), "rings", MAX_RINGS)?;
  rings
    .iter()
    .enumerate()
    .map(|(i, ring)| check_id(ring, &format!("rings[{i}]")))
    .collect()
}

fn check_members(members: &[String]) -> Result<Vec<String>, OpError> {
  check_count(members.len(), "members", MAX_MEMBERS)?;
  members
    .iter()
    .enumerate()
    .map(|(i, member)| {
      if is_inscription_id(member) {
        return Ok(member.clone());
      }
      normalize_name(member).map_or_else(
        || fail(format!("members[{i}] must be a name or an inscription id")),
        Ok,
      )
    })
    .collect()
}

/// What a guestbook entry can't hold: control characters but the line feed, and the bidirectional controls. It is a
/// stranger's text, shown as it is in terminals, lists and pages.
fn is_plain(text: &str) -> bool {
  !text.chars().any(|c| {
    c != '\n' && (c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
  })
}

fn check_sign_message(message: &str) -> Result<String, OpError> {
  let message = check_text(message, "message", 1, MAX_SIGN_CHARS)?;
  if !is_plain(&message) {
    return fail(
      "message must be plain text: no control characters but line feeds, no bidirectional controls",
    );
  }
  Ok(message)
}

fn check_hide(hide: &[String]) -> Result<Vec<String>, OpError> {
  check_count(hide.len(), "hide", MAX_HIDE)?;
  hide
    .iter()
    .enumerate()
    .map(|(i, entry)| {
      if is_inscription_id(entry) {
        return Ok(entry.clone());
      }
      normalize_name(entry).map_or_else(
        || {
          fail(format!(
            "hide[{i}] must be a sign's inscription id or a name"
          ))
        },
        Ok,
      )
    })
    .collect()
}

/// nameOp: register a name.
pub fn name_op(name: &str) -> Result<Op, OpError> {
  Op::Name { name: name.into() }.checked()
}

/// setOp: a child of the registration that points the name at a site root or any inscription.
pub fn set_op(site: &str, records: Option<Records>) -> Result<Op, OpError> {
  Op::Set {
    site: site.into(),
    records,
  }
  .checked()
}

/// commitOp: a child of the site root, one version of the site. Tree values are absolute ids or same-transaction
/// refs `i<n>`.
pub fn commit_op(
  tree: BTreeMap<String, String>,
  parent: Option<String>,
  message: Option<String>,
  rings: Option<Vec<String>>,
) -> Result<Op, OpError> {
  Op::Commit {
    tree,
    parent,
    message,
    rings,
  }
  .checked()
}

/// ringOp: a webring, or (as a child of the ring) its new title and member list.
pub fn ring_op(title: &str, members: Vec<String>) -> Result<Op, OpError> {
  Op::Ring {
    title: title.into(),
    members,
  }
  .checked()
}

/// signOp: a visitor's entry in a site's guestbook (`site` is the site's root id). With `name`, it is signed as that
/// name, and the inscription must be a child of the name's registration to prove it.
pub fn sign_op(site: &str, name: Option<&str>, message: &str) -> Result<Op, OpError> {
  Op::Sign {
    site: site.into(),
    name: name.map(String::from),
    message: message.into(),
  }
  .checked()
}

/// guestbookOp: a child of the site root, its owner's rules for the guestbook (the newest one wins): the signs hidden,
/// by id or by the name they prove, and who may sign.
pub fn guestbook_op(hide: Option<Vec<String>>, signers: Option<Signers>) -> Result<Op, OpError> {
  Op::Guestbook { hide, signers }.checked()
}

/// encodeOp: the canonical bytes of an op, ready to inscribe as its content_type: a name alone, or compact JSON with
/// keys in spec order and tree paths sorted, byte for byte what ni-protocol writes, so the same op always costs the
/// same and hashes the same.
pub fn encode_op(op: &Op) -> Result<Vec<u8>, OpError> {
  Ok(match op.checked()? {
    Op::Name { name } => name.into_bytes(),
    op => serde_json::to_vec(&op.to_json()).expect("JSON values serialize"),
  })
}

// --- parsing ---

fn text(value: &Json, min: usize, max: usize) -> Option<String> {
  let s = value.as_str()?;
  (min..=max).contains(&s.chars().count()).then(|| s.into())
}

fn id(value: &Json) -> Option<String> {
  value
    .as_str()
    .filter(|s| is_inscription_id(s))
    .map(Into::into)
}

fn records(value: &Json) -> Option<Records> {
  let object = value.as_object()?;
  if object.len() > MAX_RECORDS {
    return None;
  }
  let records = object
    .iter()
    .map(|(key, value)| {
      is_record_key(key).then_some(())?;
      Some((key.clone(), text(value, 0, MAX_RECORD_CHARS)?))
    })
    .collect::<Option<Records>>()?;
  Some(js_order(&records))
}

fn tree(value: &Json) -> Option<BTreeMap<String, String>> {
  let object = value.as_object()?;
  if !(1..=MAX_TREE_ENTRIES).contains(&object.len()) {
    return None;
  }
  object
    .iter()
    .map(|(path, reference)| {
      let reference = reference.as_str().filter(|s| is_ref(s))?;
      Some((normalize_path(path)?.into(), reference.into()))
    })
    .collect()
}

fn array(value: &Json, max: usize) -> Option<&Vec<Json>> {
  value.as_array().filter(|array| array.len() <= max)
}

fn members(value: &Json) -> Option<Vec<String>> {
  array(value, MAX_MEMBERS)?
    .iter()
    .map(|member| {
      let member = member.as_str()?;
      if is_inscription_id(member) {
        Some(member.into())
      } else {
        normalize_name(member)
      }
    })
    .collect()
}

fn sign_message(value: &Json) -> Option<String> {
  text(value, 1, MAX_SIGN_CHARS).filter(|message| is_plain(message))
}

fn hide(value: &Json) -> Option<Vec<String>> {
  array(value, MAX_HIDE)?
    .iter()
    .map(|entry| {
      let entry = entry.as_str()?;
      if is_inscription_id(entry) {
        Some(entry.into())
      } else {
        normalize_name(entry)
      }
    })
    .collect()
}

// serde_json already refuses what ni-protocol refuses on top of JSON.parse (escaped lone surrogates, numbers too big
// for a double) and anything nested more than 127 deep; the protocol's limit is lower.
fn depth_ok(value: &Json, level: usize) -> bool {
  match value {
    Json::Array(array) => level <= MAX_JSON_DEPTH && array.iter().all(|v| depth_ok(v, level + 1)),
    Json::Object(object) => {
      level <= MAX_JSON_DEPTH && object.values().all(|v| depth_ok(v, level + 1))
    }
    _ => true,
  }
}

fn media_type(content_type: &str) -> String {
  trim_space(content_type.split(';').next().unwrap_or_default()).to_lowercase()
}

/// Whether a content type is one an op may have: `application/json` or `text/plain`, parameters allowed.
pub(crate) fn is_op_type(content_type: &str) -> bool {
  matches!(
    media_type(content_type).as_str(),
    "application/json" | "text/plain"
  )
}

/// parseOp: the normalized op, or None when the body is not a valid op. A `text/plain` body that is one name and
/// nothing else is that name's registration; any other op is JSON, and its unknown fields are dropped.
pub fn parse_op(body: &[u8], content_type: &str) -> Option<Op> {
  if !is_op_type(content_type) || body.len() > MAX_OP_BYTES {
    return None;
  }
  let body = std::str::from_utf8(body).ok()?;
  if media_type(content_type) == "text/plain"
    && let Some(name) = normalize_name(body)
  {
    return Some(Op::Name { name });
  }
  let json = serde_json::from_str::<Json>(body).ok()?;
  if !depth_ok(&json, 1) {
    return None;
  }
  let object = json.as_object()?;
  if object.get("p")?.as_str()? != "ni" {
    return None;
  }
  // a field that is present must be valid, and JSON's null is present
  let required = |key: &str| object.get(key);
  let optional = |key: &str| match object.get(key) {
    None => Some(None),
    Some(value) => Some(Some(value)),
  };
  match object.get("op")?.as_str()? {
    "set" => Some(Op::Set {
      site: id(required("site")?)?,
      records: match optional("records")? {
        None => None,
        Some(value) => Some(records(value)?),
      },
    }),
    "commit" => Some(Op::Commit {
      tree: tree(required("tree")?)?,
      parent: match optional("parent")? {
        None => None,
        Some(value) => Some(id(value)?),
      },
      message: match optional("message")? {
        None => None,
        Some(value) => Some(text(value, 0, MAX_MESSAGE_CHARS)?),
      },
      rings: match optional("rings")? {
        None => None,
        Some(value) => Some(
          array(value, MAX_RINGS)?
            .iter()
            .map(id)
            .collect::<Option<_>>()?,
        ),
      },
    }),
    "ring" => Some(Op::Ring {
      title: text(required("title")?, 1, MAX_TITLE_CHARS)?,
      members: members(required("members")?)?,
    }),
    "sign" => Some(Op::Sign {
      site: id(required("site")?)?,
      name: match optional("name")? {
        None => None,
        Some(value) => Some(normalize_name(value.as_str()?)?),
      },
      message: sign_message(required("message")?)?,
    }),
    "guestbook" => Some(Op::Guestbook {
      hide: match optional("hide")? {
        None => None,
        Some(value) => Some(hide(value)?),
      },
      signers: match optional("signers")? {
        None => None,
        Some(value) => Some(Signers::parse(value.as_str()?)?),
      },
    }),
    _ => None,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const SITE: &str = "1111111111111111111111111111111111111111111111111111111111111111i0";

  fn records(pairs: &[(&str, &str)]) -> Records {
    pairs
      .iter()
      .map(|(k, v)| (k.to_string(), v.to_string()))
      .collect()
  }

  fn encoded(op: &Op) -> String {
    String::from_utf8(encode_op(op).unwrap()).unwrap()
  }

  #[test]
  fn records_keep_javascripts_order() {
    // checked against ni-protocol in Node: array indices first, in numeric order, then the rest as written
    let op = set_op(
      SITE,
      Some(records(&[
        ("b", "1"),
        ("10", "x"),
        ("a", "2"),
        ("2", "y"),
        ("01", "z"),
        ("4294967295", "w"),
        ("4294967294", "v"),
        ("0", "u"),
      ])),
    )
    .unwrap();
    assert_eq!(
      encoded(&op),
      format!(
        r#"{{"p":"ni","op":"set","site":"{SITE}","records":{{"0":"u","2":"y","10":"x","4294967294":"v","b":"1","a":"2","01":"z","4294967295":"w"}}}}"#
      )
    );
    // a repeated key keeps its first place and its last value, as JSON.parse does
    let body = format!(
      r#"{{"p":"ni","op":"set","site":"{SITE}","records":{{"b":"1","a":"2","b":"3","7":"q"}}}}"#
    );
    let op = parse_op(body.as_bytes(), "application/json").unwrap();
    assert_eq!(
      encoded(&op),
      format!(r#"{{"p":"ni","op":"set","site":"{SITE}","records":{{"7":"q","b":"3","a":"2"}}}}"#)
    );
  }

  #[test]
  fn strings_escape_as_json_stringify_does() {
    let op = commit_op(
      [("index.html".into(), "i1".into())].into(),
      None,
      Some("a\u{1}\u{1f}\u{7f}\u{2028}\"\\/é😀\n".into()),
      None,
    )
    .unwrap();
    assert_eq!(
      encoded(&op),
      "{\"p\":\"ni\",\"op\":\"commit\",\"tree\":{\"index.html\":\"i1\"},\"message\":\"a\\u0001\\u001f\u{7f}\u{2028}\\\"\\\\/é😀\\n\"}"
    );
  }

  #[test]
  fn builders_normalize_and_order() {
    assert_eq!(encoded(&name_op(" Alice.LTC ").unwrap()), "alice.ltc");
    assert_eq!(
      name_op("alice.ltc").unwrap().content_type(),
      "text/plain;charset=utf-8"
    );
    let tree = [("z.html", "i2"), ("index.html", "i1"), ("css/a.css", SITE)]
      .into_iter()
      .map(|(p, r)| (p.to_string(), r.to_string()))
      .collect();
    let op = commit_op(
      tree,
      Some(SITE.into()),
      Some("hi".into()),
      Some(vec![SITE.into()]),
    )
    .unwrap();
    assert_eq!(
      encoded(&op),
      format!(
        r#"{{"p":"ni","op":"commit","tree":{{"css/a.css":"{SITE}","index.html":"i1","z.html":"i2"}},"parent":"{SITE}","message":"hi","rings":["{SITE}"]}}"#
      )
    );
    let op = ring_op("Area 51", vec!["Bob.LITECOIN".into(), SITE.into()]).unwrap();
    assert_eq!(op.content_type(), "application/json");
    assert_eq!(
      encoded(&op),
      format!(r#"{{"p":"ni","op":"ring","title":"Area 51","members":["bob.litecoin","{SITE}"]}}"#)
    );
    let op = sign_op(SITE, Some(" Bob.LTC "), "Love the stars!\nCome back").unwrap();
    assert_eq!(
      encoded(&op),
      format!(
        r#"{{"p":"ni","op":"sign","site":"{SITE}","name":"bob.ltc","message":"Love the stars!\nCome back"}}"#
      )
    );
    assert_eq!(
      encoded(&sign_op(SITE, None, "hi").unwrap()),
      format!(r#"{{"p":"ni","op":"sign","site":"{SITE}","message":"hi"}}"#)
    );
    let op = guestbook_op(
      Some(vec![SITE.into(), "Spam.LTC".into()]),
      Some(Signers::Names),
    )
    .unwrap();
    assert_eq!(
      encoded(&op),
      format!(r#"{{"p":"ni","op":"guestbook","hide":["{SITE}","spam.ltc"],"signers":"names"}}"#)
    );
    assert_eq!(
      encoded(&guestbook_op(None, None).unwrap()),
      r#"{"p":"ni","op":"guestbook"}"#
    );
  }

  #[test]
  fn builders_say_what_is_wrong() {
    let error = |result: Result<Op, OpError>| result.unwrap_err().0;
    assert_eq!(
      error(name_op("blog.alice.ltc")),
      "\"blog.alice.ltc\" is not a valid name (label.tld, not an ICANN TLD)"
    );
    assert_eq!(
      error(name_op("alice.com")),
      "\"alice.com\" is not a valid name (label.tld, not an ICANN TLD)"
    );
    assert_eq!(
      error(set_op("alice.ltc", None)),
      "site must be an inscription id (<txid>i<n>)"
    );
    assert_eq!(
      error(set_op(SITE, Some(records(&[("Key", "x")])))),
      "record key \"Key\" must match /^[a-z0-9_-]{1,32}$/"
    );
    assert_eq!(
      error(set_op(SITE, Some(records(&[("k", &"x".repeat(257))])))),
      "records.k must be 0–256 characters"
    );
    assert_eq!(
      error(commit_op(BTreeMap::new(), None, None, None)),
      "tree must have 1–1000 entries"
    );
    let tree = |path: &str, reference: &str| [(path.to_string(), reference.to_string())].into();
    assert_eq!(
      error(commit_op(tree("/a.html", "i1"), None, None, None)),
      "\"/a.html\" is not a valid path"
    );
    assert_eq!(
      error(commit_op(tree("a.html", "i01"), None, None, None)),
      "tree[\"a.html\"] must be an inscription id or i<n>"
    );
    assert_eq!(
      error(commit_op(
        tree("a.html", "i1"),
        Some("i0".into()),
        None,
        None
      )),
      "parent must be an inscription id (<txid>i<n>)"
    );
    assert_eq!(
      error(commit_op(
        tree("a.html", "i1"),
        None,
        None,
        Some(vec![SITE.into(); 17])
      )),
      "rings has more than 16 entries"
    );
    assert_eq!(error(ring_op("", vec![])), "title must be 1–128 characters");
    assert_eq!(
      error(ring_op("x", vec!["nope".into()])),
      "members[0] must be a name or an inscription id"
    );
    assert_eq!(
      error(sign_op("bob.ltc", None, "hi")),
      "site must be an inscription id (<txid>i<n>)"
    );
    assert_eq!(
      error(sign_op(SITE, Some("nope"), "hi")),
      "\"nope\" is not a valid name (label.tld, not an ICANN TLD)"
    );
    assert_eq!(
      error(sign_op(SITE, None, "")),
      "message must be 1–280 characters"
    );
    assert_eq!(
      error(sign_op(SITE, None, &"😀".repeat(281))),
      "message must be 1–280 characters"
    );
    for unshown in [
      "a\tb",
      "a\r\nb",
      "\u{1b}[2J",
      "\u{7f}",
      "\u{85}",
      "\u{202e}",
      "\u{2068}",
    ] {
      assert_eq!(
        error(sign_op(SITE, None, unshown)),
        "message must be plain text: no control characters but line feeds, no bidirectional controls",
        "{unshown:?}"
      );
    }
    assert!(sign_op(SITE, None, &"😀".repeat(280)).is_ok());
    assert!(sign_op(SITE, None, "a\u{a0}b\u{200d}c\n").is_ok());
    assert_eq!(
      error(guestbook_op(Some(vec!["i1".into()]), None)),
      "hide[0] must be a sign's inscription id or a name"
    );
    assert_eq!(
      error(guestbook_op(Some(vec![SITE.into(); 1001]), None)),
      "hide has more than 1000 entries"
    );
    // encode_op checks an op made by hand too
    assert!(
      encode_op(&Op::Name {
        name: "nope".into()
      })
      .is_err()
    );
  }

  #[test]
  fn weight() {
    let name = Op::Name {
      name: "alice.ltc".into(),
    };
    assert_eq!(name.weight(), 9);
    // the biggest commit: 1,000 paths of 255 bytes, each with a 66-byte id, and the longest message
    let commit = Op::Commit {
      tree: (0..MAX_TREE_ENTRIES)
        .map(|i| (format!("{i:0>255}"), format!("{}i0", "0".repeat(64))))
        .collect(),
      parent: None,
      message: Some("m".repeat(MAX_MESSAGE_CHARS)),
      rings: None,
    };
    assert_eq!(
      commit.weight(),
      MAX_TREE_ENTRIES * (255 + 66 + 64) + MAX_MESSAGE_CHARS
    );
    let sign = sign_op(SITE, Some("bob.ltc"), "hi").unwrap();
    assert_eq!(sign.weight(), 66 + 7 + 2);
  }

  #[test]
  fn signers_are_exact_words() {
    for signers in [Signers::Anyone, Signers::Names, Signers::Nobody] {
      assert_eq!(Signers::parse(signers.as_str()), Some(signers));
    }
    assert_eq!(Signers::parse("Names"), None);
    assert_eq!(Signers::parse(" names"), None);
    assert_eq!(Signers::parse("everyone"), None);
  }
}
