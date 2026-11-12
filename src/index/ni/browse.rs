// What the browser asks of the index (docs/research/usability-2026-10-31.md, "What the ord fork must provide"): a
// site's guestbook as its owner's rules leave it, the feed of new sites, versions and webrings, the webrings with a
// site's neighbors in each and the sites asking to join, a random site, search by name, title and words, which names
// point at a site, a name's site host, and why a page is missing. ni-indexer (packages/indexer) gives the same answers
// from its own tables.
//
// Every answer reads what index_block keeps (mod.rs), so its work grows with the page asked for, not with the chain:
// a guestbook's counts and pages, the feed, a site's HEAD and what its index.html says. Two things are kept in memory
// for the tip, and read again when it moves: which names point at which site, and each ring's members with their
// sites.

use {super::*, bitcoin::secp256k1::rand::Rng};

/// The first bytes of a page that its title, description and keywords are read from.
const TEXT_BYTES: usize = 64 << 10;
/// A title's length at most, in characters.
pub const MAX_TITLE_CHARS: usize = 128;
/// A description's and the keywords' length at most, in characters.
pub const MAX_TEXT_CHARS: usize = 256;
/// The words of a search, at most, in characters.
pub const MAX_SEARCH_CHARS: usize = 64;
/// The sites a ring's answer lists as asking to join, at most.
const MAX_ASKING: usize = 1000;
/// The rings' members kept for the tip, at most; past it the rings are read again.
const MAX_KEPT_MEMBERS: usize = 100_000;

/// What the browser's answers keep between requests: which names point at which site, and the rings with their
/// members' sites, as of a tip.
#[derive(Default)]
pub(crate) struct Caches {
  names: Mutex<Option<(Option<BlockHash>, Arc<NameSites>)>>,
  /// held while the names are read again, so one request reads them and the others wait for its answer
  reading: Mutex<()>,
  rings: Mutex<Option<KeptRings>>,
}

/// The rings read for a tip, and how many members they hold.
struct KeptRings {
  tip: Option<BlockHash>,
  rings: HashMap<u32, Arc<LiveRing>>,
  members: usize,
}

/// Every winning name and the site its newest `set` points at, the other way round, and the names whose site host
/// is a hash (ni_protocol::site_host).
#[derive(Debug, Default)]
pub struct NameSites {
  pub by_name: BTreeMap<String, Option<InscriptionId>>,
  /// each site's names, alphabetically
  pub by_site: BTreeMap<InscriptionId, Vec<String>>,
  pub hashed: HashMap<String, String>,
}

/// A `before` that isn't one of the list's own: a 400.
#[derive(Debug, PartialEq)]
pub struct BadCursor;

/// What a page says about itself (page_text).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageText {
  pub title: Option<String>,
  pub description: Option<String>,
  pub keywords: Option<String>,
}

impl PageText {
  pub(super) fn load(
    (title, description, keywords): (Option<&str>, Option<&str>, Option<&str>),
  ) -> Self {
    Self {
      title: title.map(Into::into),
      description: description.map(Into::into),
      keywords: keywords.map(Into::into),
    }
  }

  pub(super) fn value(&self) -> (Option<&str>, Option<&str>, Option<&str>) {
    (
      self.title.as_deref(),
      self.description.as_deref(),
      self.keywords.as_deref(),
    )
  }
}

impl PageText {
  /// What a site says: what its root's metadata says of it, and for the rest its HEAD's index.html.
  fn under(self, about: &About) -> Self {
    Self {
      title: about.title.clone().or(self.title),
      description: about.description.clone().or(self.description),
      keywords: about.subject.clone().or(self.keywords),
    }
  }
}

/// What a site's root says of the site in its metadata (dublin_core).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
  pub title: Option<String>,
  pub description: Option<String>,
  pub subject: Option<String>,
  /// `site` or `app`
  pub kind: Option<String>,
}

impl About {
  fn load(
    (title, description, subject, kind): (Option<&str>, Option<&str>, Option<&str>, Option<&str>),
  ) -> Self {
    Self {
      title: title.map(Into::into),
      description: description.map(Into::into),
      subject: subject.map(Into::into),
      kind: kind.map(Into::into),
    }
  }

  pub(super) fn value(&self) -> (Option<&str>, Option<&str>, Option<&str>, Option<&str>) {
    (
      self.title.as_deref(),
      self.description.as_deref(),
      self.subject.as_deref(),
      self.kind.as_deref(),
    )
  }
}

/// What a root's metadata (tag 5) says of its site (PROTOCOL.md, Dublin Core): of a CBOR map, the text under the
/// keys `title`, `description`, `subject` and `type`, the first of each. Cleaned as a page's text is, but as
/// written, with no entities; a type is `site` or `app`, or none.
pub fn dublin_core(metadata: Option<&Value>) -> About {
  let Some(Value::Map(map)) = metadata else {
    return About::default();
  };
  let text = |key: &str, max: usize| {
    map
      .iter()
      .find(|(k, _)| k.as_text() == Some(key))
      .and_then(|(_, value)| value.as_text())
      .and_then(|text| tidy(text, max))
  };
  About {
    title: text("title", MAX_TITLE_CHARS),
    description: text("description", MAX_TEXT_CHARS),
    subject: text("subject", MAX_TEXT_CHARS),
    kind: text("type", MAX_TEXT_CHARS).filter(|kind| kind == "site" || kind == "app"),
  }
}

/// What a site's root says of it (NI_ABOUT); nothing for a root that says nothing.
fn about_of(abouts: Option<&redb::ReadOnlyTable<u32, AboutValue>>, root: u32) -> Result<About> {
  Ok(
    abouts
      .map(|abouts| abouts.get(root))
      .transpose()?
      .flatten()
      .map(|about| About::load(about.value()))
      .unwrap_or_default(),
  )
}

#[derive(Debug, Serialize)]
pub struct GuestbookRules {
  pub id: Option<InscriptionId>,
  pub signers: &'static str,
  pub hide: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct GuestbookEntry {
  pub id: InscriptionId,
  pub height: u32,
  pub time: u32,
  pub name: Option<String>,
  pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Guestbook {
  pub site: InscriptionId,
  pub name: Option<String>,
  pub rules: GuestbookRules,
  pub entries: Vec<GuestbookEntry>,
  pub count: u64,
  pub hidden: u64,
  pub more: bool,
}

#[derive(Debug, Serialize)]
pub struct FeedVersion {
  pub id: InscriptionId,
  pub height: u32,
  pub time: u32,
  pub site: InscriptionId,
  pub version: u64,
  pub message: Option<String>,
  pub names: Vec<String>,
  pub title: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FeedRing {
  pub id: InscriptionId,
  pub height: u32,
  pub time: u32,
  pub ring: InscriptionId,
  pub update: bool,
  pub title: String,
  pub members: usize,
}

/// One line of What's New: a new site (its first version), a site's next version, or a ring made or changed.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FeedItem {
  Site(FeedVersion),
  Version(FeedVersion),
  Ring(FeedRing),
}

#[derive(Debug, Serialize)]
pub struct Feed {
  pub items: Vec<FeedItem>,
  pub more: bool,
}

#[derive(Debug, Serialize)]
pub struct RingBrief {
  #[serde(flatten)]
  pub brief: Brief,
  pub title: String,
  pub members: usize,
  /// the height of its newest member list
  pub updated: u32,
}

#[derive(Debug, Serialize)]
pub struct Rings {
  pub rings: Vec<RingBrief>,
  pub more: bool,
}

/// A member of a ring as its list has it, the site it stands for, and whether that site's HEAD lists the ring back.
#[derive(Clone, Debug, Serialize)]
pub struct RingSite {
  pub member: String,
  pub site: Option<String>,
  pub listed: bool,
}

/// A site in a ring: both list each other.
#[derive(Debug, Serialize)]
pub struct RingMember {
  pub site: InscriptionId,
  /// the member as the ring lists it when that is a name, else the first name pointing at the site
  pub name: Option<String>,
  pub title: Option<String>,
}

/// A site whose HEAD lists the ring, which doesn't list it: a request to join.
#[derive(Debug, Serialize)]
pub struct RingAsking {
  pub site: InscriptionId,
  pub name: Option<String>,
  pub title: Option<String>,
  /// the height of the version from which on its versions list the ring
  pub since: u32,
}

/// GET /ni/api/ring/<id or number>: a ring's newest title, its sites, the sites asking to join, and every member as
/// its newest list has it.
#[derive(Debug, Serialize)]
pub struct RingInfo {
  #[serde(flatten)]
  pub brief: Brief,
  pub title: String,
  /// the height of its newest member list
  pub updated: u32,
  pub owner: Option<String>,
  /// its newest update, when it has one
  pub update: Option<Brief>,
  pub members: Vec<RingMember>,
  pub asking: Vec<RingAsking>,
  pub sites: Vec<RingSite>,
}

/// A ring as of a tip (ni_live_ring): its newest list, and each member's site.
#[derive(Debug)]
pub struct LiveRing {
  pub sequence_number: u32,
  pub brief: Brief,
  pub title: String,
  /// the newest member list: the ring itself, or its newest update
  pub latest: u32,
  pub updated: u32,
  pub sites: Vec<RingSite>,
  /// each member's site's sequence number, where its site is an inscription
  seqs: Vec<Option<u32>>,
}

impl LiveRing {
  /// The members in the ring, in its order: their site's HEAD lists it back.
  pub fn live(&self) -> Vec<RingSite> {
    self
      .sites
      .iter()
      .filter(|site| site.listed && site.site.is_some())
      .cloned()
      .collect()
  }
}

/// A ring a site's HEAD lists, its members in it, and the site's neighbors when it is one of them.
#[derive(Debug, Serialize)]
pub struct SiteRing {
  pub id: InscriptionId,
  pub number: i32,
  pub title: String,
  pub members: usize,
  pub member: bool,
  pub prev: Option<String>,
  pub next: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SiteRings {
  pub site: InscriptionId,
  pub rings: Vec<SiteRing>,
}

#[derive(Debug, Serialize)]
pub struct RandomSite {
  pub site: InscriptionId,
  pub name: String,
  pub names: Vec<String>,
  pub version: u64,
  pub height: u32,
}

#[derive(Debug, Serialize)]
pub struct NameHit {
  pub name: String,
  pub site: Option<InscriptionId>,
}

#[derive(Debug, Serialize)]
pub struct SiteHit {
  pub site: InscriptionId,
  pub names: Vec<String>,
  pub title: Option<String>,
  pub description: Option<String>,
  pub version: u64,
  /// `site` or `app`, when its root says
  #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
  pub kind: Option<String>,
  /// what holds the words: title, description or keywords
  #[serde(rename = "match")]
  pub matched: &'static str,
}

#[derive(Debug, Serialize)]
pub struct RingHit {
  pub id: InscriptionId,
  pub number: i32,
  pub title: String,
  pub members: usize,
}

#[derive(Debug, Serialize)]
pub struct Search {
  pub q: String,
  pub names: Vec<NameHit>,
  pub sites: Vec<SiteHit>,
  pub rings: Vec<RingHit>,
}

/// Why /ni/<who>[@pin]/<path> has nothing to serve, for the 404 page.
#[derive(Debug, PartialEq)]
pub enum Missing {
  /// neither a name nor an inscription id
  NotAName,
  /// nobody holds the name
  Free(String),
  /// a name pointing nowhere
  NoSite {
    name: String,
    owner: Option<String>,
    height: u32,
  },
  /// a site without the version the pin asks for
  NoVersion,
  /// a site without the file
  NoFile,
  /// an id that is nothing here
  Unknown,
}

/// Search words as both indexes compare them: trimmed as JavaScript's trim() does and ASCII-lowercased. None when
/// empty or longer than MAX_SEARCH_CHARS.
pub fn search_words(q: &str) -> Option<String> {
  let q = op::trim_space(q).to_ascii_lowercase();
  (!q.is_empty() && q.chars().count() <= MAX_SEARCH_CHARS).then_some(q)
}

/// The words of a text as search reads them: ASCII-lowercased, split at ASCII spaces and punctuation.
fn words(text: &str) -> Vec<String> {
  text
    .to_ascii_lowercase()
    .split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric())
    .filter(|word| !word.is_empty())
    .map(Into::into)
    .collect()
}

/// Whether every one of `words` begins a word of `text`.
fn holds_words(text: Option<&str>, words: &[String]) -> bool {
  let Some(text) = text else {
    return false;
  };
  let have = self::words(text);
  !words.is_empty()
    && words
      .iter()
      .all(|word| have.iter().any(|have| have.starts_with(word.as_str())))
}

/// What of a page holds a search (PROTOCOL.md, Search): its title holds the words as written, else its description,
/// else its keywords, has a word beginning with each of them.
fn matched(text: &PageText, q: &str, words: &[String]) -> Option<&'static str> {
  if text
    .title
    .as_ref()
    .is_some_and(|title| title.to_ascii_lowercase().contains(q))
  {
    Some("title")
  } else if holds_words(text.description.as_deref(), words) {
    Some("description")
  } else if holds_words(text.keywords.as_deref(), words) {
    Some("keywords")
  } else {
    None
  }
}

/// Text that must not reach a page, a list or a terminal as it is: control characters and bidirectional controls.
fn unshown(c: char) -> bool {
  matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// `&amp;` `&lt;` `&gt;` `&quot;` `&apos;` `&nbsp;` (a space) and numeric references, in one pass; anything else is
/// left as written.
fn decode_entities(raw: &str) -> String {
  let mut out = String::with_capacity(raw.len());
  let mut rest = raw;
  while let Some(at) = rest.find('&') {
    out.push_str(&rest[..at]);
    rest = &rest[at..];
    let decoded = rest[1..]
      .find(';')
      .filter(|end| *end <= 10)
      .and_then(|end| {
        let entity = &rest[1..=end];
        let c = match entity {
          "amp" => Some('&'),
          "lt" => Some('<'),
          "gt" => Some('>'),
          "quot" => Some('"'),
          "apos" => Some('\''),
          "nbsp" => Some(' '),
          _ => {
            let number = if let Some(hex) = entity
              .strip_prefix("#x")
              .or_else(|| entity.strip_prefix("#X"))
            {
              ((1..=6).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| u32::from_str_radix(hex, 16).ok())
                .flatten()
            } else if let Some(decimal) = entity.strip_prefix('#') {
              ((1..=7).contains(&decimal.len()) && decimal.bytes().all(|b| b.is_ascii_digit()))
                .then(|| decimal.parse::<u32>().ok())
                .flatten()
            } else {
              None
            };
            number.and_then(char::from_u32).filter(|c| *c != '\0')
          }
        };
        c.map(|c| (c, end + 2))
      });
    match decoded {
      Some((c, len)) => {
        out.push(c);
        rest = &rest[len..];
      }
      None => {
        out.push('&');
        rest = &rest[1..];
      }
    }
  }
  out.push_str(rest);
  out
}

/// Text as a list shows it: entities decoded, then tidied.
fn clean(raw: &str, max: usize) -> Option<String> {
  tidy(&decode_entities(raw), max)
}

/// Control and bidirectional characters dropped, whitespace collapsed, at most `max` characters. None when nothing
/// is left.
fn tidy(raw: &str, max: usize) -> Option<String> {
  let mut text = String::new();
  let mut space = false;
  for c in raw.chars() {
    if c == ' ' || unshown(c) {
      space = true;
      continue;
    }
    if space && !text.is_empty() {
      text.push(' ');
    }
    space = false;
    text.push(c);
  }
  let text = text
    .chars()
    .take(max)
    .collect::<String>()
    .trim_end_matches(' ')
    .to_owned();
  (!text.is_empty()).then_some(text)
}

fn is_tag_space(b: u8) -> bool {
  matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}

/// The text of the first `<title>`.
fn title_in(text: &str, lower: &str) -> Option<String> {
  let mut from = 0;
  let open = loop {
    let at = lower[from..].find("<title")? + from;
    if lower
      .as_bytes()
      .get(at + 6)
      .is_some_and(|b| is_tag_space(*b) || matches!(b, b'>' | b'/'))
    {
      break at;
    }
    from = at + 6;
  };
  let start = lower[open..].find('>')? + open + 1;
  let end = lower[start..].find("</title")? + start;
  clean(&text[start..end], MAX_TITLE_CHARS)
}

/// The `content` of the first `<meta name="description">` and of the first `<meta name="keywords">` (an empty one
/// counts too). A tag's attributes are read as HTML writes them: in any order, quoted with `"` or `'` or not at all,
/// names in any case, and the first of an attribute counts.
fn metas_in(text: &str, lower: &str) -> (Option<String>, Option<String>) {
  let bytes = lower.as_bytes();
  let (mut description, mut keywords) = (None, None);
  let mut from = 0;
  while description.is_none() || keywords.is_none() {
    let Some(at) = lower[from..].find("<meta") else {
      break;
    };
    let mut i = from + at + 5;
    from = i;
    if !bytes.get(i).is_some_and(|b| is_tag_space(*b) || *b == b'/') {
      continue;
    }
    let (mut name, mut content) = (None, None);
    loop {
      while bytes.get(i).is_some_and(|b| is_tag_space(*b) || *b == b'/') {
        i += 1;
      }
      if i >= bytes.len() || bytes[i] == b'>' {
        break;
      }
      let key = i;
      while i < bytes.len() && !is_tag_space(bytes[i]) && !matches!(bytes[i], b'/' | b'>' | b'=') {
        i += 1;
      }
      let key = &lower[key..i];
      while bytes.get(i).is_some_and(|b| is_tag_space(*b)) {
        i += 1;
      }
      let mut value = "";
      if bytes.get(i) == Some(&b'=') {
        i += 1;
        while bytes.get(i).is_some_and(|b| is_tag_space(*b)) {
          i += 1;
        }
        match bytes.get(i) {
          Some(&quote @ (b'"' | b'\'')) => {
            let end = lower[i + 1..]
              .find(char::from(quote))
              .map_or(bytes.len(), |end| i + 1 + end);
            value = &text[i + 1..end];
            i = (end + 1).min(bytes.len());
          }
          _ => {
            let start = i;
            while i < bytes.len() && !is_tag_space(bytes[i]) && bytes[i] != b'>' {
              i += 1;
            }
            value = &text[start..i];
          }
        }
      }
      if key == "name" && name.is_none() {
        name = Some(value);
      } else if key == "content" && content.is_none() {
        content = Some(value);
      }
    }
    from = i;
    let Some(name) = name else {
      continue;
    };
    let content = || clean(content.unwrap_or_default(), MAX_TEXT_CHARS);
    if name.eq_ignore_ascii_case("description") && description.is_none() {
      description = Some(content());
    } else if name.eq_ignore_ascii_case("keywords") && keywords.is_none() {
      keywords = Some(content());
    }
  }
  (description.flatten(), keywords.flatten())
}

/// What a page says about itself, by the rule both indexes share (PROTOCOL.md, Search). In the first 64 KiB of an HTML
/// file's body, as decoded UTF-8 (invalid bytes replaced): the text of the first `<title>`, and the `content` of the
/// first `<meta name="description">` and `<meta name="keywords">`. Each with entities decoded, control and
/// bidirectional characters dropped, whitespace collapsed, and at most MAX_TITLE_CHARS (the title) or MAX_TEXT_CHARS
/// characters. Nothing for anything but HTML.
pub fn page_text(content_type: Option<&str>, body: &[u8]) -> PageText {
  let Some(media) = content_type.and_then(|content_type| content_type.split(';').next()) else {
    return PageText::default();
  };
  if !op::trim_space(media).eq_ignore_ascii_case("text/html") {
    return PageText::default();
  }
  let text = String::from_utf8_lossy(&body[..body.len().min(TEXT_BYTES)]);
  let lower = text.to_ascii_lowercase();
  let (description, keywords) = metas_in(&text, &lower);
  PageText {
    title: title_in(&text, &lower),
    description,
    keywords,
  }
}

/// `-12` or `34`: an inscription number as a ring's address may have it.
fn is_number(text: &str) -> bool {
  let digits = text.strip_prefix('-').unwrap_or(text);
  !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

impl Index {
  /// Which names point at which site (each name's newest `set`), as of the tip.
  pub fn ni_name_sites(&self) -> Result<Arc<NameSites>> {
    let Some(ni) = self.ni() else {
      return Ok(Default::default());
    };
    let tip = self.block_hash(None)?;
    let kept = || {
      ni.browse
        .names
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(at, _)| *at == tip)
        .map(|(_, sites)| sites.clone())
    };
    if let Some(sites) = kept() {
      return Ok(sites);
    }
    let _reading = ni.browse.reading.lock().unwrap();
    if let Some(sites) = kept() {
      return Ok(sites);
    }
    let mut sites = NameSites::default();
    {
      let rtx = self.database.begin_read()?;
      if let Some(names) = ni_table(&rtx, NI_NAME_TO_REGISTRATION)? {
        let sets = ni_table(&rtx, NI_SETS)?;
        for entry in names.iter()? {
          let (name, registration) = entry?;
          let name = name.value().to_owned();
          let site = match &sets {
            Some(sets) => sets
              .get(registration.value())?
              .map(|set| InscriptionId::load(set.value().1)),
            None => None,
          };
          if let Some(site) = site {
            sites.by_site.entry(site).or_default().push(name.clone());
          }
          if let Some(host) = op::site_host(&name).filter(|host| host.starts_with("h--")) {
            sites.hashed.insert(host, name.clone());
          }
          sites.by_name.insert(name, site);
        }
      }
    }
    let sites = Arc::new(sites);
    *ni.browse.names.lock().unwrap() = Some((tip, sites.clone()));
    Ok(sites)
  }

  /// A site by a name pointing at it or by its root id, with the name (normalized) when asked by one. None for a
  /// name pointing nowhere, or an id that isn't an inscription here.
  pub fn ni_site_of(&self, text: &str) -> Result<Option<(InscriptionId, Option<String>)>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let Some((root, by_name)) = self.ni_target(text)? else {
      return Ok(None);
    };
    if self.get_inscription_entry(root)?.is_none() {
      return Ok(None);
    }
    Ok(Some((
      root,
      if by_name {
        op::normalize_name(text)
      } else {
        None
      },
    )))
  }

  /// GET /ni/api/guestbook/<name or root>: the entries the site owner's rules let through, newest first, `limit` of
  /// them older than `before` (a sign of this guestbook). A sign's name counts when the sign is a child of that
  /// name's winning registration; otherwise it is anonymous. None for a name pointing at no site, or an id that isn't
  /// an inscription. The counts and the entries that show are kept as blocks are indexed (Guestbooks, mod.rs).
  pub fn ni_guestbook(
    &self,
    text: &str,
    limit: usize,
    before: Option<&str>,
  ) -> Result<Option<Result<Guestbook, BadCursor>>> {
    let Some((root, name)) = self.ni_site_of(text)? else {
      return Ok(None);
    };
    let site = root.store();
    let rtx = self.database.begin_read()?;
    let entries = rtx.open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?;
    let entry = |sequence_number: u32| -> Result<InscriptionEntry> {
      Ok(InscriptionEntry::load(
        entries.get(sequence_number)?.unwrap().value(),
      ))
    };
    let rules = match ni_table(&rtx, NI_RULES)? {
      Some(table) => match table.get(site)? {
        Some(value) => {
          let (op, signers, hide) = value.value();
          GuestbookRules {
            id: Some(entry(op)?.id),
            signers: signers_of(signers).as_str(),
            hide: hide.into_iter().map(Into::into).collect(),
          }
        }
        None => GuestbookRules {
          id: None,
          signers: op::Signers::Anyone.as_str(),
          hide: Vec::new(),
        },
      },
      None => GuestbookRules {
        id: None,
        signers: op::Signers::Anyone.as_str(),
        hide: Vec::new(),
      },
    };
    let (all, count) = match ni_table(&rtx, NI_GUESTBOOKS)? {
      Some(table) => table
        .get(site)?
        .map(|counts| counts.value())
        .unwrap_or_default(),
      None => (0, 0),
    };
    let (Some(signs), Some(shown)) = (ni_table(&rtx, NI_SIGNS)?, ni_table(&rtx, NI_SHOWN)?) else {
      return Ok(Some(match before {
        Some(_) => Err(BadCursor),
        None => Ok(Guestbook {
          site: root,
          name,
          rules,
          entries: Vec::new(),
          count,
          hidden: all - count,
          more: false,
        }),
      }));
    };
    let end = match before {
      None => u32::MAX,
      Some(before) => {
        let sign = match op::is_inscription_id(before) {
          true => rtx
            .open_table(INSCRIPTION_ID_TO_SEQUENCE_NUMBER)?
            .get(&before.parse::<InscriptionId>()?.store())?
            .map(|sign| sign.value()),
          false => None,
        };
        match sign {
          Some(sign)
            if signs
              .get(sign)?
              .is_some_and(|value| value.value().0 == site) =>
          {
            sign
          }
          _ => return Ok(Some(Err(BadCursor))),
        }
      }
    };
    let mut page = Vec::new();
    let mut more = false;
    for item in shown.range((site, 0)..(site, end))?.rev() {
      if page.len() == limit {
        more = true;
        break;
      }
      let sign = item?.0.value().1;
      let (proved, message) = {
        let value = signs.get(sign)?.unwrap();
        let (_, claimed, message, proved) = value.value();
        (
          claimed.filter(|_| proved).map(str::to_owned),
          message.to_owned(),
        )
      };
      let entry = entry(sign)?;
      page.push(GuestbookEntry {
        id: entry.id,
        height: entry.height,
        time: entry.timestamp,
        name: proved,
        message,
      });
    }
    Ok(Some(Ok(Guestbook {
      site: root,
      name,
      rules,
      entries: page,
      count,
      hidden: all - count,
      more,
    })))
  }

  /// GET /ni/api/new: new sites, versions and rings, newest first, `limit` of them older than `before` (an op's id, or
  /// a height). A version belongs to its first parent's site; a ring update to the ring that is its parent. NI_FEED
  /// holds only these, so a page reads its own items and nothing else; a height is turned into a position with
  /// ord's HEIGHT_TO_LAST_SEQUENCE_NUMBER.
  pub fn ni_feed(
    &self,
    before: Option<&str>,
    limit: usize,
  ) -> Result<Option<Result<Feed, BadCursor>>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let rtx = self.database.begin_read()?;
    let Some(feed) = ni_table(&rtx, NI_FEED)? else {
      return Ok(Some(Ok(Feed {
        items: Vec::new(),
        more: false,
      })));
    };
    let below = match before {
      None => u32::MAX,
      Some(before) if !before.is_empty() && before.bytes().all(|b| b.is_ascii_digit()) => {
        let Ok(height) = before.parse::<u32>() else {
          return Ok(Some(Err(BadCursor)));
        };
        match height.checked_sub(1) {
          None => 0,
          Some(last) => match rtx.open_table(HEIGHT_TO_LAST_SEQUENCE_NUMBER)?.get(last)? {
            Some(next) => next.value(),
            // past the tip everything is older; below the first inscriptions nothing is
            None if self.block_height()?.is_some_and(|tip| last > tip.n()) => u32::MAX,
            None => 0,
          },
        }
      }
      // an op's id, as ni-indexer has it
      Some(before) => {
        let sign = match op::is_inscription_id(before) {
          true => rtx
            .open_table(INSCRIPTION_ID_TO_SEQUENCE_NUMBER)?
            .get(&before.parse::<InscriptionId>()?.store())?
            .map(|sequence_number| sequence_number.value()),
          false => None,
        };
        match sign {
          Some(sequence_number)
            if ni_table(&rtx, NI_OPS)?
              .map(|ops| ops.get(sequence_number).map(|op| op.is_some()))
              .transpose()?
              == Some(true) =>
          {
            sequence_number
          }
          _ => return Ok(Some(Err(BadCursor))),
        }
      }
    };
    let names = self.ni_name_sites()?;
    let entries = rtx.open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?;
    let entry = |sequence_number: u32| -> Result<InscriptionEntry> {
      Ok(InscriptionEntry::load(
        entries.get(sequence_number)?.unwrap().value(),
      ))
    };
    let (pages, abouts) = (ni_table(&rtx, NI_PAGES)?, ni_table(&rtx, NI_ABOUT)?);
    let mut items = Vec::new();
    let mut more = false;
    for item in feed.range(..below)?.rev() {
      if items.len() == limit {
        more = true;
        break;
      }
      let item = item?;
      let sequence_number = item.0.value();
      let (code, height, of, number, text, file) = item.1.value();
      let this = entry(sequence_number)?;
      if code == kind::COMMIT {
        let site = entry(of)?.id;
        let title = match (about_of(abouts.as_ref(), of)?.title, file, &pages) {
          (Some(title), ..) => Some(title),
          (None, Some(file), Some(pages)) => pages
            .get(file)?
            .and_then(|text| text.value().0.map(str::to_owned)),
          _ => None,
        };
        let version = FeedVersion {
          id: this.id,
          height,
          time: this.timestamp,
          site,
          version: u64::from(number),
          message: text.map(str::to_owned),
          names: names.by_site.get(&site).cloned().unwrap_or_default(),
          title,
        };
        items.push(if number == 1 {
          FeedItem::Site(version)
        } else {
          FeedItem::Version(version)
        });
      } else {
        items.push(FeedItem::Ring(FeedRing {
          id: this.id,
          height,
          time: this.timestamp,
          ring: entry(of)?.id,
          update: code == kind::RING_UPDATE,
          title: text.unwrap_or_default().to_owned(),
          members: usize::try_from(number).unwrap(),
        }));
      }
    }
    Ok(Some(Ok(Feed { items, more })))
  }

  /// A ring by its id or its inscription number: its sequence number. None for anything but a ring.
  pub fn ni_ring_of(&self, text: &str) -> Result<Option<u32>> {
    let sequence_number = if op::is_inscription_id(text) {
      self
        .get_inscription_entry(text.parse()?)?
        .map(|entry| entry.sequence_number)
    } else if is_number(text) {
      match text.parse::<i32>() {
        Ok(number) => self
          .database
          .begin_read()?
          .open_table(INSCRIPTION_NUMBER_TO_SEQUENCE_NUMBER)?
          .get(number)?
          .map(|sequence_number| sequence_number.value()),
        Err(_) => None,
      }
    } else {
      None
    };
    Ok(match sequence_number {
      Some(sequence_number) if self.ni_kind(sequence_number)? == Some(kind::RING) => {
        Some(sequence_number)
      }
      _ => None,
    })
  }

  /// GET /ni/api/rings: the rings, newest first, with their newest title and member count, `limit` of them older than
  /// `before` (a ring's id or number).
  pub fn ni_rings(
    &self,
    before: Option<&str>,
    limit: usize,
  ) -> Result<Option<Result<Rings, BadCursor>>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let below = match before {
      None => u32::MAX,
      Some(before) => match self.ni_ring_of(before)? {
        Some(ring) => ring,
        None => return Ok(Some(Err(BadCursor))),
      },
    };
    let rtx = self.database.begin_read()?;
    let (Some(rings), Some(states)) = (ni_table(&rtx, NI_RINGS)?, ni_table(&rtx, NI_RING_STATES)?)
    else {
      return Ok(Some(Ok(Rings {
        rings: Vec::new(),
        more: false,
      })));
    };
    let entries = rtx.open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?;
    let mut out = Vec::new();
    let mut more = false;
    for ring in rings.range(..below)?.rev() {
      if out.len() == limit {
        more = true;
        break;
      }
      let ring = ring?.0.value();
      let entry = InscriptionEntry::load(entries.get(ring)?.unwrap().value());
      let state = states.get(ring)?.unwrap();
      let (_, updated, title, members) = state.value();
      out.push(RingBrief {
        brief: Brief {
          id: entry.id,
          number: entry.inscription_number,
          height: entry.height,
        },
        title: title.into(),
        members: members.len(),
        updated,
      });
    }
    Ok(Some(Ok(Rings { rings: out, more })))
  }

  /// A ring as of the tip, kept until the tip moves: its newest list, and each member's site and whether that site's
  /// HEAD lists the ring back. None for anything but a ring.
  pub fn ni_live_ring(&self, ring: u32) -> Result<Option<Arc<LiveRing>>> {
    let Some(ni) = self.ni() else {
      return Ok(None);
    };
    let tip = self.block_hash(None)?;
    if let Some(kept) = ni.browse.rings.lock().unwrap().as_ref()
      && kept.tip == tip
      && let Some(live) = kept.rings.get(&ring)
    {
      return Ok(Some(live.clone()));
    }
    let Some(state) = self.ni_ring_state(ring)? else {
      return Ok(None);
    };
    let entry = self.ni_entry(ring)?;
    let names = self.ni_name_sites()?;
    let id = entry.id.store();
    let mut sites = Vec::new();
    let mut seqs = Vec::new();
    {
      let rtx = self.database.begin_read()?;
      let ids = rtx.open_table(INSCRIPTION_ID_TO_SEQUENCE_NUMBER)?;
      let heads = ni_table(&rtx, NI_HEADS)?;
      for member in &state.members {
        let site = if op::is_inscription_id(member) {
          Some(member.parse::<InscriptionId>()?)
        } else {
          names.by_name.get(member).copied().flatten()
        };
        let seq = match site {
          Some(site) => ids.get(&site.store())?.map(|seq| seq.value()),
          None => None,
        };
        let listed = match (seq, &heads) {
          (Some(seq), Some(heads)) => heads
            .get(seq)?
            .is_some_and(|head| head.value().3.contains(&id)),
          _ => false,
        };
        sites.push(RingSite {
          member: member.clone(),
          site: site.map(|site| site.to_string()),
          listed,
        });
        seqs.push(seq);
      }
    }
    let live = Arc::new(LiveRing {
      sequence_number: ring,
      brief: Brief {
        id: entry.id,
        number: entry.inscription_number,
        height: entry.height,
      },
      title: state.title,
      latest: state.latest,
      updated: state.updated,
      sites,
      seqs,
    });
    let mut kept = ni.browse.rings.lock().unwrap();
    let members = live.sites.len();
    if !kept
      .as_ref()
      .is_some_and(|kept| kept.tip == tip && kept.members + members <= MAX_KEPT_MEMBERS)
    {
      *kept = Some(KeptRings {
        tip,
        rings: HashMap::new(),
        members: 0,
      });
    }
    let kept = kept.as_mut().unwrap();
    if kept.rings.insert(ring, live.clone()).is_none() {
      kept.members += members;
    }
    Ok(Some(live))
  }

  /// A ring by id or number, and its members that are in it (it lists them, and their HEAD lists it back), in its
  /// order. None for no ring.
  pub fn ni_ring_live(&self, ring: &str) -> Result<Option<(Arc<LiveRing>, Vec<RingSite>)>> {
    let Some(ring) = self.ni_ring_of(ring)? else {
      return Ok(None);
    };
    Ok(self.ni_live_ring(ring)?.map(|ring| {
      let live = ring.live();
      (ring, live)
    }))
  }

  /// GET /ni/api/ring/<id or number>: the ring's newest title, its sites, the sites asking to join (oldest request
  /// first), and every member as its newest list has it.
  pub fn ni_ring(&self, text: &str) -> Result<Option<RingInfo>> {
    let Some(ring) = self.ni_ring_of(text)? else {
      return Ok(None);
    };
    let Some(live) = self.ni_live_ring(ring)? else {
      return Ok(None);
    };
    let names = self.ni_name_sites()?;
    let first_name = |site: &InscriptionId| {
      names
        .by_site
        .get(site)
        .and_then(|names| names.first())
        .cloned()
    };
    let rtx = self.database.begin_read()?;
    let entries = rtx.open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?;
    let (heads, pages) = (ni_table(&rtx, NI_HEADS)?, ni_table(&rtx, NI_PAGES)?);
    let abouts = ni_table(&rtx, NI_ABOUT)?;
    let title_of = |site: u32| -> Result<Option<String>> {
      if let Some(title) = about_of(abouts.as_ref(), site)?.title {
        return Ok(Some(title));
      }
      let (Some(heads), Some(pages)) = (&heads, &pages) else {
        return Ok(None);
      };
      let Some(file) = heads.get(site)?.and_then(|head| head.value().2) else {
        return Ok(None);
      };
      Ok(
        pages
          .get(file)?
          .and_then(|text| text.value().0.map(str::to_owned)),
      )
    };
    let mut members = Vec::new();
    let mut inside = HashSet::new();
    for (site, seq) in live.sites.iter().zip(&live.seqs) {
      let (true, Some(id), Some(seq)) = (site.listed, &site.site, seq) else {
        continue;
      };
      let id = id.parse::<InscriptionId>()?;
      inside.insert(*seq);
      members.push(RingMember {
        site: id,
        name: op::normalize_name(&site.member).or_else(|| first_name(&id)),
        title: title_of(*seq)?,
      });
    }
    let mut asking = Vec::new();
    if let Some(table) = ni_table(&rtx, NI_RING_SITES)? {
      let ring_id = live.brief.id.store();
      for item in table.range((ring_id, 0)..=(ring_id, u32::MAX))? {
        let item = item?;
        let site = item.0.value().1;
        if inside.contains(&site) {
          continue;
        }
        let (since, height) = item.1.value();
        let id = InscriptionEntry::load(entries.get(site)?.unwrap().value()).id;
        asking.push((since, id.to_string(), id, height, site));
      }
    }
    asking.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    asking.truncate(MAX_ASKING);
    let asking = asking
      .into_iter()
      .map(|(_, _, id, since, site)| {
        Ok(RingAsking {
          site: id,
          name: first_name(&id),
          title: title_of(site)?,
          since,
        })
      })
      .collect::<Result<Vec<RingAsking>>>()?;
    let update = (live.latest != ring)
      .then(|| -> Result<Brief> {
        let entry = InscriptionEntry::load(entries.get(live.latest)?.unwrap().value());
        Ok(Brief {
          id: entry.id,
          number: entry.inscription_number,
          height: entry.height,
        })
      })
      .transpose()?;
    Ok(Some(RingInfo {
      brief: live.brief.clone(),
      title: live.title.clone(),
      updated: live.updated,
      owner: self.ni_owner(ring)?,
      update,
      members,
      asking,
      sites: live.sites.clone(),
    }))
  }

  /// Which of a ring's live members `from` is: the member as the ring lists it, or a name or root of its site.
  pub fn ni_ring_position(&self, live: &[RingSite], from: &str) -> Result<Option<usize>> {
    let member = op::normalize_name(from).unwrap_or_else(|| from.to_owned());
    let root = self.ni_target(from)?.map(|(root, _)| root.to_string());
    Ok(
      live
        .iter()
        .position(|site| site.member == member || (root.is_some() && site.site == root)),
    )
  }

  /// GET /ni/api/site/<root>/rings: each ring the site's HEAD lists, how many sites are in it, and the site's
  /// neighbors there when the ring lists it too. None for no site. Each ring's members are read once a block.
  pub fn ni_site_rings(&self, root: &str) -> Result<Option<SiteRings>> {
    if !op::is_inscription_id(root) {
      return Ok(None);
    }
    let Some(entry) = self.get_inscription_entry(root.parse()?)? else {
      return Ok(None);
    };
    let Some(head) = self.ni_head(entry.sequence_number)? else {
      return Ok(None);
    };
    let mut out = Vec::new();
    for ring in head.rings {
      let Some(ring) = self.ni_ring_of(&ring.to_string())? else {
        continue;
      };
      let Some(ring) = self.ni_live_ring(ring)? else {
        continue;
      };
      let live = ring.live();
      let n = live.len();
      let at = live
        .iter()
        .position(|site| site.site.as_deref() == Some(root));
      out.push(SiteRing {
        id: ring.brief.id,
        number: ring.brief.number,
        title: ring.title.clone(),
        members: n,
        member: at.is_some(),
        prev: at.map(|i| live[(i + n - 1) % n].member.clone()),
        next: at.map(|i| live[(i + 1) % n].member.clone()),
      });
    }
    Ok(Some(SiteRings {
      site: entry.id,
      rings: out,
    }))
  }

  /// The sites that have a version and a name pointing at them, in root order, with their HEAD.
  fn ni_named_sites(&self) -> Result<Vec<(InscriptionId, Vec<String>, u32)>> {
    let names = self.ni_name_sites()?;
    let rtx = self.database.begin_read()?;
    let Some(heads) = ni_table(&rtx, NI_HEADS)? else {
      return Ok(Vec::new());
    };
    let ids = rtx.open_table(INSCRIPTION_ID_TO_SEQUENCE_NUMBER)?;
    let mut out = Vec::new();
    for (site, names) in &names.by_site {
      let Some(sequence_number) = ids.get(&site.store())?.map(|seq| seq.value()) else {
        continue;
      };
      if heads.get(sequence_number)?.is_some() {
        out.push((*site, names.clone(), sequence_number));
      }
    }
    Ok(out)
  }

  /// GET /ni/api/random?not=<names or roots>: a site with a version and a name, not one of `not`. None when there
  /// is none.
  pub fn ni_random(&self, not: &[&str]) -> Result<Option<RandomSite>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let mut excluded = HashSet::new();
    for text in not {
      if let Some((root, _)) = self.ni_target(text)? {
        excluded.insert(root);
      }
    }
    let candidates = self
      .ni_named_sites()?
      .into_iter()
      .filter(|(site, ..)| !excluded.contains(site))
      .collect::<Vec<(InscriptionId, Vec<String>, u32)>>();
    if candidates.is_empty() {
      return Ok(None);
    }
    let (site, names, sequence_number) =
      &candidates[bitcoin::secp256k1::rand::thread_rng().gen_range(0..candidates.len())];
    let Some(head) = self.ni_head(*sequence_number)? else {
      return Ok(None);
    };
    Ok(Some(RandomSite {
      site: *site,
      name: names[0].clone(),
      names: names.clone(),
      version: u64::from(head.versions),
      height: self.ni_entry(head.commit)?.height,
    }))
  }

  /// GET /ni/api/search?q=: names that start with the words, then names that hold them elsewhere (each
  /// alphabetically); sites whose HEAD's title holds the words, then those whose description and then keywords have a
  /// word beginning with each of them (PROTOCOL.md, Search), each newest HEAD first; rings whose title holds the
  /// words, newest first. At most `limit` of each. `q` is already search_words. What a page says is kept with its
  /// site's HEAD, so nothing is read from the node.
  pub fn ni_search(&self, q: &str, limit: usize) -> Result<Option<Search>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let sites = self.ni_name_sites()?;
    let names = sites
      .by_name
      .range(q.to_owned()..)
      .take_while(|(name, _)| name.starts_with(q))
      .chain(
        sites
          .by_name
          .iter()
          .filter(|(name, _)| !name.starts_with(q) && name.contains(q)),
      )
      .take(limit)
      .map(|(name, site)| NameHit {
        name: name.clone(),
        site: *site,
      })
      .collect();

    let words = words(q);
    let tier = |matched: &str| match matched {
      "title" => 0,
      "description" => 1,
      _ => 2,
    };
    let rtx = self.database.begin_read()?;
    let entries = rtx.open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?;
    let mut found = Vec::new();
    if let (Some(heads), Some(pages)) = (ni_table(&rtx, NI_HEADS)?, ni_table(&rtx, NI_PAGES)?) {
      let abouts = ni_table(&rtx, NI_ABOUT)?;
      for head in heads.iter()? {
        let head = head?;
        let root = head.0.value();
        let (commit, versions, file, _) = head.1.value();
        let about = about_of(abouts.as_ref(), root)?;
        let text = file
          .map(|file| pages.get(file))
          .transpose()?
          .flatten()
          .map(|text| PageText::load(text.value()))
          .unwrap_or_default()
          .under(&about);
        if let Some(matched) = matched(&text, q, &words) {
          let site = InscriptionEntry::load(entries.get(root)?.unwrap().value()).id;
          found.push((
            tier(matched),
            commit,
            site.to_string(),
            site,
            versions,
            text,
            about.kind,
            matched,
          ));
        }
      }
    }
    found.sort_by(|a, b| (a.0, cmp::Reverse(a.1), &a.2).cmp(&(b.0, cmp::Reverse(b.1), &b.2)));
    let site_hits = found
      .into_iter()
      .take(limit)
      .map(|(_, _, _, site, versions, text, kind, matched)| SiteHit {
        site,
        names: sites.by_site.get(&site).cloned().unwrap_or_default(),
        title: text.title,
        description: text.description,
        version: u64::from(versions),
        kind,
        matched,
      })
      .collect();

    let mut ring_hits = Vec::new();
    if let (Some(rings), Some(states)) =
      (ni_table(&rtx, NI_RINGS)?, ni_table(&rtx, NI_RING_STATES)?)
    {
      for ring in rings.iter()?.rev() {
        if ring_hits.len() == limit {
          break;
        }
        let ring = ring?.0.value();
        let state = states.get(ring)?.unwrap();
        let (_, _, title, members) = state.value();
        if title.to_ascii_lowercase().contains(q) {
          let entry = InscriptionEntry::load(entries.get(ring)?.unwrap().value());
          ring_hits.push(RingHit {
            id: entry.id,
            number: entry.inscription_number,
            title: title.into(),
            members: members.len(),
          });
        }
      }
    }

    Ok(Some(Search {
      q: q.to_owned(),
      names,
      sites: site_hits,
      rings: ring_hits,
    }))
  }

  /// The name a site host's `h--` label stands for, among the registered names.
  pub fn ni_hashed_host(&self, label: &str) -> Result<Option<String>> {
    Ok(self.ni_name_sites()?.hashed.get(label).cloned())
  }

  /// Why /ni/<who>[@pin]/<path> serves nothing: what the 404 page says.
  pub fn ni_missing(&self, who: &str, pin: Pin) -> Result<Missing> {
    let site = if op::is_inscription_id(who) {
      who.parse::<InscriptionId>()?
    } else {
      let Some(name) = op::normalize_name(who) else {
        return Ok(Missing::NotAName);
      };
      let Some(inscription) = self.ni_registration(&name)? else {
        return Ok(Missing::Free(name));
      };
      match self.ni_target(&name)? {
        Some((site, _)) => site,
        None => {
          return Ok(Missing::NoSite {
            owner: self.ni_owner(inscription.entry.sequence_number)?,
            height: inscription.entry.height,
            name,
          });
        }
      }
    };
    let Some((_, children)) = self.ni_site_children(site)? else {
      return Ok(Missing::Unknown);
    };
    let versions = op::list_versions(&children, op_child);
    if !versions.is_empty() && op::select_version(&versions, pin, height_of).is_none() {
      return Ok(Missing::NoVersion);
    }
    Ok(Missing::NoFile)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn html_title(content_type: Option<&str>, body: &[u8]) -> Option<String> {
    page_text(content_type, body).title
  }

  #[test]
  fn titles() {
    let title = |body: &str| html_title(Some("text/html;charset=utf-8"), body.as_bytes());
    assert_eq!(
      title("<html><head><TITLE>Bob's  Bait\n Shop</title>"),
      Some("Bob's Bait Shop".into())
    );
    assert_eq!(
      title("<title lang=en>Fish &amp; Chips &#38; &#x26; &lt;3&nbsp;!</title>"),
      Some("Fish & Chips & & <3 !".into())
    );
    assert_eq!(
      title("<titles>no</titles><title>yes</title>"),
      Some("yes".into())
    );
    assert_eq!(
      title("<title>&#0; &#xD800; &AMP; &bogus;</title>"),
      Some("&#0; &#xD800; &AMP; &bogus;".into())
    );
    assert_eq!(
      title("<title>a\u{202e}b\u{7}c</title>"),
      Some("a b c".into())
    );
    assert_eq!(title("<title>   </title>"), None);
    assert_eq!(title("<title>never closed"), None);
    assert_eq!(title("no title"), None);
    assert_eq!(
      title(&format!("<title>{} b</title>", "a".repeat(127))),
      Some("a".repeat(127))
    );
    assert_eq!(html_title(Some("text/plain"), b"<title>x</title>"), None);
    assert_eq!(html_title(None, b"<title>x</title>"), None);
  }

  #[test]
  fn descriptions_and_keywords() {
    let text = |body: &str| page_text(Some("text/html"), body.as_bytes());
    let page = text(
      "<head><META CONTENT='Pies &amp; dumplings,\n  from my kitchen' Name=Description>\
       <meta name=\"keywords\" content=\"recipes, cooking\"><meta name=description content=second></head>",
    );
    assert_eq!(
      page.description.as_deref(),
      Some("Pies & dumplings, from my kitchen")
    );
    assert_eq!(page.keywords.as_deref(), Some("recipes, cooking"));
    assert_eq!(page.title, None);
    // the first of an attribute counts; a tag that only starts like one isn't one; values may hold `>`
    let page = text(
      "<metadata name=description content=no><meta name=keywords name=description content=\"a > b\" content=c/>",
    );
    assert_eq!(page.description, None);
    assert_eq!(page.keywords.as_deref(), Some("a > b"));
    assert_eq!(
      text("<meta name=\"description\" content=\"   \"><meta name=description content=x>")
        .description,
      None
    );
    assert_eq!(
      text(&format!(
        "<meta name=description content=\"{}\">",
        "é".repeat(300)
      ))
      .description
      .map(|d| d.chars().count()),
      Some(256)
    );
    assert_eq!(
      page_text(Some("text/plain"), b"<meta name=description content=x>"),
      PageText::default()
    );
  }

  #[test]
  fn search_reads_titles_then_words() {
    let page = PageText {
      title: Some("Grandma Ruth's Recipes".into()),
      description: Some("Home cooking: pies, dumplings & the cookies".into()),
      keywords: Some("baking, family-dinner".into()),
    };
    let find = |q: &str| matched(&page, q, &words(q));
    assert_eq!(find("ruth's rec"), Some("title"));
    assert_eq!(find("cooking"), Some("description"));
    assert_eq!(find("cook pie"), Some("description"));
    assert_eq!(find("dinner"), Some("keywords"));
    assert_eq!(find("ooking"), None);
    assert_eq!(find("cooking baking"), None);
    assert_eq!(find("--"), None);
  }

  #[test]
  fn search_words_are_trimmed_and_lowercased() {
    assert_eq!(search_words("  Pixel "), Some("pixel".into()));
    assert_eq!(search_words(" "), None);
    assert_eq!(search_words(&"a".repeat(65)), None);
    assert_eq!(
      words("Café, NI-browser 2.0"),
      ["café", "ni", "browser", "2", "0"]
    );
  }
}
