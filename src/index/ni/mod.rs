// The New Internet (NI): names, sites and rings as Litecoin inscriptions (docs/PROTOCOL.md in The New Internet).
//
// Everything NI is an inscription whose newest valid child is its current state: a name registration's newest `set`
// child holds its records, a site root's `commit` children are its versions, a ring's newest `ring` child holds its
// members. ord already indexes parents, children and owners. The index keeps, block by block in index_block below,
// what would otherwise take a walk through every child, or every op on the chain, at query time:
//
//   NI_NAME_TO_REGISTRATION  each name's registration: its first valid inscription, which wins for good
//   NI_OPS                   every valid op by kind and height, for the counts and the feed's cursors
//   NI_SITES, NI_RINGS       the site roots (with their first version's height) and the rings
//   NI_SITE_TO_SIGNS         a site's guestbook entries, which are not its children
//   NI_FEED                  the commits and ring ops, with what What's New shows of each
//   NI_SETS                  a registration's newest `set`, and the site it points at
//   NI_HEADS                 a site's HEAD: its number, its index.html, and the rings it lists
//   NI_PAGES                 what an index.html says (title, description, keywords), by file: content never changes
//   NI_ABOUT                 what a site's root says of the site in its metadata (Dublin Core), read once
//   NI_SIGNS … NI_RULES      each sign (its site, name, message, and whether it proves the name), the signs a site's
//                            rules let through (its guestbook's pages), how many, and the rules
//   NI_RING_STATES           a ring's newest title and members
//   NI_RING_SITES            the sites whose HEAD lists a ring, and since which version
//   NI_FILES, NI_FILE_TYPES… every inscription with a body of its own by its type, and each type there is (files.rs)
//
// Everything else is read when asked, from ord's children and the inscriptions' content; parsed ops are cached by
// inscription id. browse.rs answers the browser: guestbooks, the feed, webrings, random sites, search and missing
// pages.
//
// NI reads every block ord does, from the first inscription on: a name's first inscription wins, however old. So an
// index built without NI, or by another version of NI (VERSION), is refused when it opens, and has to be built again.

use super::*;

mod browse;
mod files;
pub mod ltc20;
pub mod op;

pub use {
  browse::*,
  files::*,
  op::{Op, Pin},
};

define_table! { NI_NAME_TO_REGISTRATION, &str, u32 }
define_table! { NI_SETTINGS, &str, u64 }
define_table! { NI_OPS, u32, (u8, u32) }
define_table! { NI_SITES, u32, u32 }
define_table! { NI_RINGS, u32, u32 }
define_multimap_table! { NI_SITE_TO_SIGNS, InscriptionIdValue, u32 }
define_table! { NI_FEED, u32, FeedValue }
define_table! { NI_SETS, u32, (u32, InscriptionIdValue) }
define_table! { NI_HEADS, u32, HeadValue }
define_table! { NI_PAGES, InscriptionIdValue, PageValue }
define_table! { NI_ABOUT, u32, AboutValue }
define_table! { NI_SIGNS, u32, SignValue }
define_table! { NI_SHOWN, (InscriptionIdValue, u32), () }
define_table! { NI_GUESTBOOKS, InscriptionIdValue, (u64, u64) }
define_table! { NI_RULES, InscriptionIdValue, RulesValue }
define_table! { NI_RING_STATES, u32, RingStateValue }
define_table! { NI_RING_SITES, (InscriptionIdValue, u32), (u32, u32) }

/// NI_FEED: the kind, the height, the site a version counts in (its first parent) or the ring, the version's number
/// there or the ring's member count, the message or the ring's title, and the version's index.html.
type FeedValue = (
  u8,
  u32,
  u32,
  u32,
  Option<&'static str>,
  Option<InscriptionIdValue>,
);
/// NI_HEADS: the newest commit, how many versions there are, its index.html, and the rings it lists.
type HeadValue = (
  u32,
  u32,
  Option<InscriptionIdValue>,
  Vec<InscriptionIdValue>,
);
/// NI_PAGES: the title, the description and the keywords.
type PageValue = (
  Option<&'static str>,
  Option<&'static str>,
  Option<&'static str>,
);
/// NI_ABOUT: the title, the description, the subject and the type.
type AboutValue = (
  Option<&'static str>,
  Option<&'static str>,
  Option<&'static str>,
  Option<&'static str>,
);
/// NI_SIGNS: the site, the name it claims, the message, and whether it proves the name.
type SignValue = (InscriptionIdValue, Option<&'static str>, &'static str, bool);
/// NI_RULES: the newest `guestbook` op, who may sign (signers_code), and what it hides.
type RulesValue = (u32, u8, Vec<&'static str>);
/// NI_RING_STATES: the newest member list (the ring or its newest update), its height, title and members.
type RingStateValue = (u32, u32, &'static str, Vec<&'static str>);

/// What NI_OPS keeps of each valid op, by sequence number, with its height.
pub(crate) mod kind {
  pub const NAME: u8 = 0;
  pub const SET: u8 = 1;
  pub const COMMIT: u8 = 2;
  /// a ring: a `ring` op none of whose parents is one
  pub const RING: u8 = 3;
  /// a `ring` op that is a child of one, so a ring's new title and members
  pub const RING_UPDATE: u8 = 4;
  pub const SIGN: u8 = 5;
  pub const GUESTBOOK: u8 = 6;
}

/// the block after the last one NI saw, to catch an index that another ord updated without NI
const NEXT: &str = "next";
/// what the tables hold and how: an index kept by another version of NI is refused rather than misread
const VERSION: &str = "version";
/// 1: names are plain text, and a name's first inscription wins (PROTOCOL.md, Names)
/// 2: what a root's metadata says of its site is kept (NI_ABOUT)
/// 3: every file is kept by its type (NI_FILES)
/// 4: LTC-20 tokens and balances, as ord20-indexer counts them (ltc20.rs)
const TABLES_VERSION: u64 = 4;
/// The op cache's budget, in Op::weight plus CACHED_OP_OVERHEAD per entry. Most ops are tiny, but a commit can
/// hold 1,000 paths, and anyone can inscribe as many as they like.
const MAX_CACHED_OP_BYTES: usize = 256 << 20;
/// what the cache's map spends on an entry besides the op
const CACHED_OP_OVERHEAD: usize = 128;

/// A valid op in a block, with its inscription's entry.
struct Found {
  sequence_number: u32,
  entry: InscriptionEntry,
  op: Op,
}

/// A block as index_ops reads it: its height, its transactions (an index.html is often among them) and ord's ids.
struct Block<'a, 't> {
  height: u32,
  txdata: &'a [(Transaction, Txid)],
  ids: &'a Table<'t, InscriptionIdValue, u32>,
}

/// signers as NI_RULES keeps it
fn signers_code(signers: Option<op::Signers>) -> u8 {
  match signers {
    None | Some(op::Signers::Anyone) => 0,
    Some(op::Signers::Names) => 1,
    Some(op::Signers::Nobody) => 2,
  }
}

fn signers_of(code: u8) -> op::Signers {
  match code {
    1 => op::Signers::Names,
    2 => op::Signers::Nobody,
    _ => op::Signers::Anyone,
  }
}

/// A guestbook's rules as index_ops applies them, its hidden signs by sequence number.
struct Rules {
  signers: op::Signers,
  signs: HashSet<u32>,
  names: HashSet<String>,
}

impl Rules {
  /// Whether a sign shows: `proved` is the name it proves, if any.
  fn shows(&self, sign: u32, proved: Option<&str>) -> bool {
    (match self.signers {
      op::Signers::Anyone => true,
      op::Signers::Names => proved.is_some(),
      op::Signers::Nobody => false,
    }) && !self.signs.contains(&sign)
      && !proved.is_some_and(|name| self.names.contains(name))
  }
}

/// The guestbook tables as index_ops writes them, with each site's rules read once a block.
struct Guestbooks<'t> {
  by_site: MultimapTable<'t, InscriptionIdValue, u32>,
  signs: Table<'t, u32, SignValue>,
  shown: Table<'t, (InscriptionIdValue, u32), ()>,
  counts: Table<'t, InscriptionIdValue, (u64, u64)>,
  rules: Table<'t, InscriptionIdValue, RulesValue>,
  read: HashMap<InscriptionIdValue, Arc<Rules>>,
}

impl<'t> Guestbooks<'t> {
  fn open(wtx: &'t WriteTransaction) -> Result<Self> {
    Ok(Self {
      by_site: wtx.open_multimap_table(NI_SITE_TO_SIGNS)?,
      signs: wtx.open_table(NI_SIGNS)?,
      shown: wtx.open_table(NI_SHOWN)?,
      counts: wtx.open_table(NI_GUESTBOOKS)?,
      rules: wtx.open_table(NI_RULES)?,
      read: HashMap::new(),
    })
  }

  /// A site's rules: its newest `guestbook` op's, or the defaults. A hidden id that isn't an inscription yet hides
  /// nothing until it is one.
  fn rules_of(
    &mut self,
    ids: &Table<InscriptionIdValue, u32>,
    site: InscriptionIdValue,
  ) -> Result<Arc<Rules>> {
    if let Some(rules) = self.read.get(&site) {
      return Ok(rules.clone());
    }
    let mut rules = Rules {
      signers: op::Signers::Anyone,
      signs: HashSet::new(),
      names: HashSet::new(),
    };
    if let Some(value) = self.rules.get(site)? {
      let (_, signers, hide) = value.value();
      rules.signers = signers_of(signers);
      for entry in hide {
        if op::is_inscription_id(entry) {
          if let Some(sign) = ids.get(&entry.parse::<InscriptionId>()?.store())? {
            rules.signs.insert(sign.value());
          }
        } else {
          rules.names.insert(entry.to_owned());
        }
      }
    }
    let rules = Arc::new(rules);
    self.read.insert(site, rules.clone());
    Ok(rules)
  }

  fn add(&mut self, site: InscriptionIdValue, signs: u64, shown: u64) -> Result {
    let (all, visible) = self
      .counts
      .get(site)?
      .map(|counts| counts.value())
      .unwrap_or_default();
    self.counts.insert(site, (all + signs, visible + shown))?;
    Ok(())
  }

  /// A new sign: kept, and counted as its site's rules say.
  fn sign(
    &mut self,
    ids: &Table<InscriptionIdValue, u32>,
    site: InscriptionIdValue,
    sign: u32,
    name: Option<&str>,
    message: &str,
    proved: bool,
  ) -> Result {
    self.by_site.insert(site, sign)?;
    let shows = self
      .rules_of(ids, site)?
      .shows(sign, name.filter(|_| proved));
    self.signs.insert(sign, (site, name, message, proved))?;
    if shows {
      self.shown.insert((site, sign), ())?;
    }
    self.add(site, 1, u64::from(shows))
  }

  /// A site's new rules, applied to every sign it has, earlier ones included.
  fn set_rules(
    &mut self,
    ids: &Table<InscriptionIdValue, u32>,
    site: InscriptionIdValue,
    op: u32,
    signers: Option<op::Signers>,
    hide: &[String],
  ) -> Result {
    self.rules.insert(
      site,
      (
        op,
        signers_code(signers),
        hide.iter().map(String::as_str).collect::<Vec<&str>>(),
      ),
    )?;
    self.read.remove(&site);
    let rules = self.rules_of(ids, site)?;
    let signs = self
      .by_site
      .get(site)?
      .map(|sign| Ok(sign?.value()))
      .collect::<Result<Vec<u32>>>()?;
    let (mut all, mut visible) = (0, 0);
    for sign in signs {
      let Some(proved) = self.signs.get(sign)?.map(|value| {
        let (_, name, _, proved) = value.value();
        name.filter(|_| proved).map(str::to_owned)
      }) else {
        continue;
      };
      all += 1;
      let shows = rules.shows(sign, proved.as_deref());
      let was = self.shown.get((site, sign))?.is_some();
      if shows && !was {
        self.shown.insert((site, sign), ())?;
      } else if !shows && was {
        self.shown.remove((site, sign))?;
      }
      visible += u64::from(shows);
    }
    self.counts.insert(site, (all, visible))?;
    Ok(())
  }
}

pub(crate) struct Ni {
  ops: Mutex<OpCache>,
  browse: browse::Caches,
}

/// Parsed ops by inscription id, emptied when they would pass MAX_CACHED_OP_BYTES.
#[derive(Default)]
struct OpCache {
  ops: HashMap<InscriptionId, Option<Arc<Op>>>,
  bytes: usize,
}

/// The tables' version and the next block, if NI has indexed a block.
fn stored(database: &Database) -> Result<Option<(Option<u64>, u32)>> {
  let rtx = database.begin_read()?;
  let table = match rtx.open_table(NI_SETTINGS) {
    Ok(table) => table,
    Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
    Err(err) => return Err(err.into()),
  };
  let next = table.get(NEXT)?.unwrap().value();
  Ok(Some((
    table.get(VERSION)?.map(|value| value.value()),
    u32::try_from(next).unwrap(),
  )))
}

/// A table NI keeps, or None before NI has indexed a block.
fn ni_table<K: redb::Key + 'static, V: redb::Value + 'static>(
  rtx: &redb::ReadTransaction,
  table: TableDefinition<K, V>,
) -> Result<Option<ReadOnlyTable<K, V>>> {
  match rtx.open_table(table) {
    Ok(table) => Ok(Some(table)),
    Err(redb::TableError::TableDoesNotExist(_)) => Ok(None),
    Err(err) => Err(err.into()),
  }
}

/// Parents in order, each once: ord keeps one child however often a parent is named.
fn unique(parents: &[u32]) -> Vec<u32> {
  let mut out = Vec::with_capacity(parents.len());
  for parent in parents {
    if !out.contains(parent) {
      out.push(*parent);
    }
  }
  out
}

impl Ni {
  /// NI for this index: with --index-ni, or when the index was built with it, as ord keeps its other index flags.
  /// None otherwise, and without an inscription index. NI reads every block from the index's first, so an index it
  /// didn't keep from the start, or kept with other tables, is refused.
  pub(crate) fn open(index: &Index) -> Result<Option<Self>> {
    if !index.index_inscriptions {
      return Ok(None);
    }
    let count = index.block_count()?;
    match stored(&index.database)? {
      Some((version, next)) => {
        ensure!(
          version == Some(TABLES_VERSION),
          "this index's NI tables are from another version of NI: build a new index"
        );
        ensure!(
          next == count,
          "this index was updated without NI from block {next} to {count}, so its NI names are incomplete: build a \
           new index"
        );
      }
      None if !index.settings.index_ni_raw() => return Ok(None),
      None => ensure!(
        count == 0,
        "this index was built without --index-ni, so it has no NI names: build a new index"
      ),
    }
    Ok(Some(Self {
      ops: Default::default(),
      browse: Default::default(),
    }))
  }

  /// The updater's hook, after a block's inscriptions are indexed: new name registrations that may win, and every
  /// valid op with what it changes; and LTC-20's messages and transfers, which need each input's value
  /// (`input_values`, by transaction, as the updater found them).
  pub(super) fn index_block(
    &self,
    index: &Index,
    wtx: &WriteTransaction,
    block: &updater::BlockData,
    height: u32,
    input_values: &[Vec<u64>],
    id_to_sequence_number: &Table<'_, InscriptionIdValue, u32>,
  ) -> Result {
    {
      let mut settings = wtx.open_table(NI_SETTINGS)?;
      settings.insert(VERSION, TABLES_VERSION)?;
      settings.insert(NEXT, u64::from(height + 1))?;
    }

    // a block's envelopes, read once for the ops and for the files
    let envelopes = block
      .txdata
      .iter()
      .map(|(tx, txid)| (*txid, ParsedEnvelope::from_transaction(tx)))
      .filter(|(_, envelopes)| !envelopes.is_empty())
      .collect::<Vec<(Txid, Vec<ParsedEnvelope>)>>();
    files::index_block(wtx, &envelopes, id_to_sequence_number)?;
    ltc20::index_block(
      index,
      wtx,
      block,
      height,
      input_values,
      &envelopes,
      id_to_sequence_number,
    )?;
    let found = self.ops_in(wtx, &envelopes, id_to_sequence_number)?;
    {
      // the first valid inscription of a name wins: the lowest sequence number, which a later block never has
      let mut names = wtx.open_table(NI_NAME_TO_REGISTRATION)?;
      for found in &found {
        let Op::Name { name } = &found.op else {
          continue;
        };
        if names
          .get(name.as_str())?
          .is_none_or(|winner| found.sequence_number < winner.value())
        {
          names.insert(name.as_str(), found.sequence_number)?;
        }
      }
    }
    self.index_ops(
      index,
      wtx,
      &Block {
        height,
        txdata: &block.txdata,
        ids: id_to_sequence_number,
      },
      &found,
    )?;

    Ok(())
  }

  /// A block's valid ops: bound inscriptions with an entry.
  fn ops_in(
    &self,
    wtx: &WriteTransaction,
    envelopes: &[(Txid, Vec<ParsedEnvelope>)],
    id_to_sequence_number: &Table<'_, InscriptionIdValue, u32>,
  ) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    let mut entries = None;
    for (txid, envelopes) in envelopes {
      for (i, envelope) in envelopes.iter().enumerate() {
        let Some(op) = op::inscription_op(&envelope.payload) else {
          continue;
        };
        let id = InscriptionId {
          txid: *txid,
          index: u32::try_from(i).unwrap(),
        };
        let Some(sequence_number) = id_to_sequence_number.get(&id.store())?.map(|v| v.value())
        else {
          continue;
        };
        if entries.is_none() {
          entries = Some(wtx.open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?);
        }
        let entry = InscriptionEntry::load(
          entries
            .as_ref()
            .unwrap()
            .get(sequence_number)?
            .unwrap()
            .value(),
        );
        if Charm::Unbound.is_set(entry.charms) {
          continue;
        }
        found.push(Found {
          sequence_number,
          entry,
          op,
        });
      }
    }
    Ok(found)
  }

  /// Each op in NI_OPS, and what it changes: a registration's newest set, a site's HEAD and the rings it lists, a
  /// ring's newest list, a guestbook's entries and rules, and What's New. A `ring` op is an update when one of its
  /// parents is a ring op, whatever that one is.
  fn index_ops(
    &self,
    index: &Index,
    wtx: &WriteTransaction,
    block: &Block,
    found: &[Found],
  ) -> Result {
    let height = block.height;
    let mut ops = wtx.open_table(NI_OPS)?;
    let mut sites = wtx.open_table(NI_SITES)?;
    let mut rings = wtx.open_table(NI_RINGS)?;
    let mut feed = wtx.open_table(NI_FEED)?;
    let mut sets = wtx.open_table(NI_SETS)?;
    let mut heads = wtx.open_table(NI_HEADS)?;
    let mut pages = wtx.open_table(NI_PAGES)?;
    let mut abouts = wtx.open_table(NI_ABOUT)?;
    let mut ring_states = wtx.open_table(NI_RING_STATES)?;
    let mut ring_sites = wtx.open_table(NI_RING_SITES)?;
    let mut books = Guestbooks::open(wtx)?;
    let names = wtx.open_table(NI_NAME_TO_REGISTRATION)?;
    let entries = wtx.open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?;
    for found in found {
      let sequence_number = found.sequence_number;
      let parents = unique(&found.entry.parents);
      let code = match &found.op {
        Op::Name { .. } => kind::NAME,
        Op::Set { site, .. } => {
          let site = site.parse::<InscriptionId>()?.store();
          for parent in &parents {
            sets.insert(parent, (sequence_number, site))?;
          }
          kind::SET
        }
        Op::Commit {
          message,
          rings: listed,
          ..
        } => {
          let file = op::file_path(&found.op, &found.entry.id.to_string(), "")
            .map(|id| id.parse::<InscriptionId>())
            .transpose()?;
          if let Some(file) = file {
            Self::page(index, &mut pages, block, file)?;
          }
          let listed = listed
            .iter()
            .flatten()
            .map(|ring| Ok(ring.parse::<InscriptionId>()?.store()))
            .collect::<Result<Vec<InscriptionIdValue>>>()?;
          let mut number = None;
          for parent in &parents {
            if sites.get(parent)?.is_none() {
              sites.insert(parent, height)?;
              // a root's metadata never changes: read with its first version
              let root = InscriptionEntry::load(entries.get(parent)?.unwrap().value()).id;
              if let Some(root) = Self::inscription_at(index, block, root)? {
                let about = dublin_core(root.metadata().as_ref());
                if about != About::default() {
                  abouts.insert(parent, about.value())?;
                }
              }
            }
            let (versions, before) = match heads.get(parent)? {
              Some(head) => {
                let (_, versions, _, rings) = head.value();
                (versions, rings)
              }
              None => (0, Vec::new()),
            };
            heads.insert(
              parent,
              (
                sequence_number,
                versions + 1,
                file.map(|file| file.store()),
                listed.clone(),
              ),
            )?;
            number.get_or_insert(versions + 1);
            for ring in before.iter().filter(|ring| !listed.contains(ring)) {
              ring_sites.remove((*ring, *parent))?;
            }
            for ring in listed.iter().filter(|ring| !before.contains(ring)) {
              ring_sites.insert((*ring, *parent), (sequence_number, height))?;
            }
          }
          if let (Some(site), Some(number)) = (parents.first(), number) {
            feed.insert(
              sequence_number,
              (
                kind::COMMIT,
                height,
                *site,
                number,
                message.as_deref(),
                file.map(|file| file.store()),
              ),
            )?;
          }
          kind::COMMIT
        }
        Op::Ring { title, members } => {
          let state = (
            sequence_number,
            height,
            title.as_str(),
            members.iter().map(String::as_str).collect::<Vec<&str>>(),
          );
          let mut update = false;
          let mut ring = None;
          for parent in &parents {
            match ops.get(parent)?.map(|value| value.value().0) {
              Some(kind::RING) => {
                update = true;
                ring.get_or_insert(*parent);
                ring_states.insert(parent, &state)?;
              }
              Some(kind::RING_UPDATE) => update = true,
              _ => {}
            }
          }
          let code = if update {
            kind::RING_UPDATE
          } else {
            rings.insert(sequence_number, height)?;
            ring_states.insert(sequence_number, &state)?;
            ring = Some(sequence_number);
            kind::RING
          };
          if let Some(ring) = ring {
            feed.insert(
              sequence_number,
              (
                code,
                height,
                ring,
                u32::try_from(members.len()).unwrap(),
                Some(title.as_str()),
                None,
              ),
            )?;
          }
          code
        }
        Op::Sign {
          site,
          name,
          message,
        } => {
          let proved = match name {
            Some(name) => names
              .get(name.as_str())?
              .is_some_and(|winner| parents.contains(&winner.value())),
            None => false,
          };
          books.sign(
            block.ids,
            site.parse::<InscriptionId>()?.store(),
            sequence_number,
            name.as_deref(),
            message,
            proved,
          )?;
          kind::SIGN
        }
        Op::Guestbook { hide, signers } => {
          for parent in &parents {
            let site = InscriptionEntry::load(entries.get(parent)?.unwrap().value())
              .id
              .store();
            books.set_rules(
              block.ids,
              site,
              sequence_number,
              *signers,
              hide.as_deref().unwrap_or_default(),
            )?;
          }
          kind::GUESTBOOK
        }
      };
      ops.insert(sequence_number, (code, height))?;
    }
    Ok(())
  }

  /// What an index.html says (NI_PAGES), read once per file: from this block when the file is in it, else from the
  /// node. A delegate's content stands in for its own, as /content serves it. Nothing is kept for an id that isn't an
  /// inscription yet, so a later version reads it again.
  fn page(
    index: &Index,
    pages: &mut Table<InscriptionIdValue, PageValue>,
    block: &Block,
    file: InscriptionId,
  ) -> Result {
    if pages.get(file.store())?.is_some() {
      return Ok(());
    }
    let Some(mut inscription) = Self::inscription_at(index, block, file)? else {
      return Ok(());
    };
    if let Some(delegate) = inscription.delegate() {
      let Some(content) = Self::inscription_at(index, block, delegate)? else {
        return Ok(());
      };
      inscription = content;
    }
    let encoding = inscription.content_encoding();
    let text = inscription
      .body()
      .and_then(|body| op::decode_body(body, encoding.as_ref().map(|e| e.as_bytes())))
      .map(|body| page_text(inscription.content_type(), &body))
      .unwrap_or_default();
    pages.insert(file.store(), text.value())?;
    Ok(())
  }

  /// An inscription while a block is indexed: from the block when its reveal is in it, else from the node.
  fn inscription_at(
    index: &Index,
    block: &Block,
    id: InscriptionId,
  ) -> Result<Option<Inscription>> {
    if block.ids.get(&id.store())?.is_none() {
      return Ok(None);
    }
    let fetched;
    let tx = match block.txdata.iter().find(|(_, txid)| *txid == id.txid) {
      Some((tx, _)) => tx,
      None => match index.get_transaction(id.txid)? {
        Some(tx) => {
          fetched = tx;
          &fetched
        }
        None => return Ok(None),
      },
    };
    Ok(
      ParsedEnvelope::from_transaction(tx)
        .into_iter()
        .nth(usize::try_from(id.index).unwrap())
        .map(|envelope| envelope.payload),
    )
  }

  /// The op an inscription carries, from the cache or its content.
  fn op(&self, index: &Index, id: InscriptionId) -> Result<Option<Arc<Op>>> {
    if let Some(op) = self.ops.lock().unwrap().ops.get(&id) {
      return Ok(op.clone());
    }
    // a transaction the node can't find now is not cached as "not an op"
    let Some(inscription) = index.get_inscription_by_id(id)? else {
      return Ok(None);
    };
    let op = op::inscription_op(&inscription).map(Arc::new);
    let weight = CACHED_OP_OVERHEAD + op.as_deref().map_or(0, Op::weight);
    let mut cache = self.ops.lock().unwrap();
    if cache.bytes + weight > MAX_CACHED_OP_BYTES {
      cache.ops.clear();
      cache.bytes = 0;
    }
    if cache.ops.insert(id, op.clone()).is_none() {
      cache.bytes += weight;
    }
    Ok(op)
  }
}

/// An inscription and the op it carries, if it is a valid one.
#[derive(Clone, Debug)]
pub struct NiInscription {
  pub entry: InscriptionEntry,
  pub op: Option<Arc<Op>>,
}

impl NiInscription {
  pub fn brief(&self) -> Brief {
    Brief {
      id: self.entry.id,
      number: self.entry.inscription_number,
      height: self.entry.height,
    }
  }
}

// The JSON the gateway serves, in the same shapes as ni-indexer's API (packages/indexer/README.md).

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Brief {
  pub id: InscriptionId,
  pub number: i32,
  pub height: u32,
}

#[derive(Debug, Serialize)]
pub struct NameRegistration {
  #[serde(flatten)]
  pub brief: Brief,
  pub owner: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct NameSet {
  #[serde(flatten)]
  pub brief: Brief,
  pub site: String,
  pub records: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
pub struct NameInfo {
  pub name: String,
  /// the registration's
  #[serde(skip)]
  pub sequence_number: u32,
  pub registration: NameRegistration,
  pub set: Option<NameSet>,
}

#[derive(Debug, Serialize)]
pub struct SiteVersionBrief {
  pub id: InscriptionId,
  pub number: u64,
  pub height: u32,
  pub message: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SiteVersionInfo {
  pub id: InscriptionId,
  pub number: u64,
  pub height: u32,
  pub message: Option<String>,
  pub parent: Option<String>,
  pub rings: Vec<String>,
  pub tree: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
pub struct SiteInfo {
  pub root: InscriptionId,
  pub owner: Option<String>,
  /// the names pointing at it, alphabetically
  pub names: Vec<String>,
  pub versions: Vec<SiteVersionBrief>,
  /// None when the pin selects no version
  pub version: Option<SiteVersionInfo>,
}

#[derive(Debug, Serialize)]
pub struct OwnedName {
  pub name: String,
  pub id: InscriptionId,
}

#[derive(Debug, Serialize)]
pub struct OwnerInfo {
  pub address: String,
  pub names: Vec<OwnedName>,
  pub sites: Vec<InscriptionId>,
  pub rings: Vec<InscriptionId>,
  pub indexed: bool,
}

#[derive(Debug, Serialize)]
pub struct NiStatus {
  pub chain: String,
  pub height: Option<u32>,
  pub ord_height: Option<u32>,
  pub ops: u64,
  pub names: u64,
  pub sites: u64,
  pub rings: u64,
  pub signs: u64,
}

/// What /ni/<name or root>[@pin]/<path> serves.
#[derive(Debug, PartialEq)]
pub struct NiFile {
  pub id: InscriptionId,
  /// nothing can change what the URL serves: a root id with a version pin, or a height pin at or below the tip
  pub immutable: bool,
}

/// A site's HEAD (NI_HEADS): its newest commit, how many versions it has, its index.html and the rings it lists.
#[derive(Debug, Default)]
pub struct Head {
  pub commit: u32,
  pub versions: u32,
  pub file: Option<InscriptionId>,
  pub rings: Vec<InscriptionId>,
}

/// A ring's newest member list (NI_RING_STATES): the ring or its newest update, its height, title and members.
#[derive(Debug)]
pub struct RingState {
  pub latest: u32,
  pub updated: u32,
  pub title: String,
  pub members: Vec<String>,
}

/// A site version's resolved fields, from the commit op.
fn version_info(version: &op::SiteVersion<NiInscription>) -> SiteVersionInfo {
  let child = version.child;
  let Some(Op::Commit {
    tree,
    parent,
    message,
    rings,
  }) = child.op.as_deref()
  else {
    unreachable!("versions are commits");
  };
  let commit_id = child.entry.id.to_string();
  SiteVersionInfo {
    id: child.entry.id,
    number: version.number,
    height: child.entry.height,
    message: message.clone(),
    parent: parent.clone(),
    rings: rings.clone().unwrap_or_default(),
    tree: tree
      .iter()
      .map(|(path, reference)| {
        (
          path.clone(),
          op::resolve_ref(reference, &commit_id).unwrap(),
        )
      })
      .collect(),
  }
}

fn op_child(child: &NiInscription) -> Option<&Op> {
  child.op.as_deref()
}

fn height_of(child: &NiInscription) -> u32 {
  child.entry.height
}

// The resolver: PROTOCOL.md's rules at query time, as ni-indexer's resolve.js has them, for the gateway and for
// explorer pages. Each returns None when there is nothing to show (NI off, unknown, or invalid).
impl Index {
  pub(crate) fn ni(&self) -> Option<&Ni> {
    self.ni.as_ref()
  }

  fn ni_entry(&self, sequence_number: u32) -> Result<InscriptionEntry> {
    Ok(InscriptionEntry::load(
      self
        .database
        .begin_read()?
        .open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?
        .get(sequence_number)?
        .unwrap()
        .value(),
    ))
  }

  /// An inscription with its op, if the op is valid: bound, and parsed.
  pub fn ni_inscription(&self, entry: InscriptionEntry) -> Result<NiInscription> {
    let Some(ni) = self.ni() else {
      return Ok(NiInscription { entry, op: None });
    };
    let op = if Charm::Unbound.is_set(entry.charms) {
      None
    } else {
      ni.op(self, entry.id)?
    };
    Ok(NiInscription { entry, op })
  }

  /// An inscription's children with their ops, in ord's order (oldest first).
  pub fn ni_children(&self, sequence_number: u32) -> Result<Vec<NiInscription>> {
    let entries = {
      let rtx = self.database.begin_read()?;
      let children = rtx.open_multimap_table(SEQUENCE_NUMBER_TO_CHILDREN)?;
      let entries = rtx.open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?;
      children
        .get(sequence_number)?
        .map(|child| {
          Ok(InscriptionEntry::load(
            entries.get(child?.value())?.unwrap().value(),
          ))
        })
        .collect::<Result<Vec<InscriptionEntry>>>()?
    };
    entries
      .into_iter()
      .map(|entry| self.ni_inscription(entry))
      .collect()
  }

  /// What kind of op an inscription is (NI_OPS), if it is a valid one.
  fn ni_kind(&self, sequence_number: u32) -> Result<Option<u8>> {
    Ok(match ni_table(&self.database.begin_read()?, NI_OPS)? {
      Some(table) => table.get(sequence_number)?.map(|value| value.value().0),
      None => None,
    })
  }

  /// A registration's newest `set` (NI_SETS), and the site it points at.
  fn ni_set(&self, registration: u32) -> Result<Option<(u32, InscriptionId)>> {
    Ok(match ni_table(&self.database.begin_read()?, NI_SETS)? {
      Some(table) => table.get(registration)?.map(|value| {
        let (set, site) = value.value();
        (set, InscriptionId::load(site))
      }),
      None => None,
    })
  }

  /// A site's HEAD (NI_HEADS), None when it has no version.
  pub fn ni_head(&self, site: u32) -> Result<Option<Head>> {
    Ok(match ni_table(&self.database.begin_read()?, NI_HEADS)? {
      Some(table) => table.get(site)?.map(|value| {
        let (commit, versions, file, rings) = value.value();
        Head {
          commit,
          versions,
          file: file.map(InscriptionId::load),
          rings: rings.into_iter().map(InscriptionId::load).collect(),
        }
      }),
      None => None,
    })
  }

  /// A ring's newest member list (NI_RING_STATES), None for anything but a ring.
  pub fn ni_ring_state(&self, ring: u32) -> Result<Option<RingState>> {
    Ok(
      match ni_table(&self.database.begin_read()?, NI_RING_STATES)? {
        Some(table) => table.get(ring)?.map(|value| {
          let (latest, updated, title, members) = value.value();
          RingState {
            latest,
            updated,
            title: title.into(),
            members: members.into_iter().map(Into::into).collect(),
          }
        }),
        None => None,
      },
    )
  }

  /// The registration of a name (normalized): its first valid inscription.
  pub fn ni_registration(&self, name: &str) -> Result<Option<NiInscription>> {
    let rtx = self.database.begin_read()?;
    let Some(table) = ni_table(&rtx, NI_NAME_TO_REGISTRATION)? else {
      return Ok(None);
    };
    let Some(sequence_number) = table.get(name)?.map(|value| value.value()) else {
      return Ok(None);
    };
    Ok(Some(self.ni_inscription(self.ni_entry(sequence_number)?)?))
  }

  /// The current address of an inscription's output, as /r/inscription has it.
  pub fn ni_owner(&self, sequence_number: u32) -> Result<Option<String>> {
    let Some(satpoint) = self
      .database
      .begin_read()?
      .open_table(SEQUENCE_NUMBER_TO_SATPOINT)?
      .get(sequence_number)?
      .map(|satpoint| SatPoint::load(*satpoint.value()))
    else {
      return Ok(None);
    };
    if satpoint.outpoint == unbound_outpoint() {
      return Ok(None);
    }
    let Some(tx) = self.get_transaction(satpoint.outpoint.txid)? else {
      return Ok(None);
    };
    Ok(
      tx.output
        .get(usize::try_from(satpoint.outpoint.vout).unwrap())
        .and_then(|output| {
          self
            .settings
            .chain()
            .address_from_script(&output.script_pubkey)
            .ok()
        })
        .map(|address| address.to_string()),
    )
  }

  /// GET /ni/api/status
  pub fn ni_status(&self) -> Result<Option<NiStatus>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let rtx = self.database.begin_read()?;
    fn count<K: redb::Key + 'static, V: redb::Value + 'static>(
      rtx: &redb::ReadTransaction,
      table: TableDefinition<K, V>,
    ) -> Result<u64> {
      Ok(match ni_table(rtx, table)? {
        Some(table) => table.len()?,
        None => 0,
      })
    }
    let signs = match rtx.open_multimap_table(NI_SITE_TO_SIGNS) {
      Ok(table) => table.len()?,
      Err(redb::TableError::TableDoesNotExist(_)) => 0,
      Err(err) => return Err(err.into()),
    };
    let height = self.block_height()?.map(|height| height.n());
    Ok(Some(NiStatus {
      chain: self.settings.chain().to_string(),
      height,
      ord_height: height,
      ops: count(&rtx, NI_OPS)?,
      names: count(&rtx, NI_NAME_TO_REGISTRATION)?,
      sites: count(&rtx, NI_SITES)?,
      rings: count(&rtx, NI_RINGS)?,
      signs,
    }))
  }

  /// GET /ni/api/name/<name>: the winning registration and its newest `set`.
  pub fn ni_name(&self, text: &str) -> Result<Option<NameInfo>> {
    let Some(name) = op::normalize_name(text) else {
      return Ok(None);
    };
    let Some(inscription) = self.ni_registration(&name)? else {
      return Ok(None);
    };
    let set = match self.ni_set(inscription.entry.sequence_number)? {
      Some((set, _)) => {
        let set = self.ni_inscription(self.ni_entry(set)?)?;
        let Some(Op::Set { site, records }) = set.op.as_deref() else {
          bail!("can't read set {}", set.entry.id);
        };
        Some(NameSet {
          brief: set.brief(),
          site: site.clone(),
          records: records.iter().flatten().cloned().collect(),
        })
      }
      None => None,
    };
    Ok(Some(NameInfo {
      name,
      sequence_number: inscription.entry.sequence_number,
      registration: NameRegistration {
        brief: inscription.brief(),
        owner: self.ni_owner(inscription.entry.sequence_number)?,
      },
      set,
    }))
  }

  /// A name's site root, or an id as is (with whether it came from a name).
  fn ni_target(&self, text: &str) -> Result<Option<(InscriptionId, bool)>> {
    if op::is_inscription_id(text) {
      return Ok(Some((text.parse()?, false)));
    }
    let Some(name) = op::normalize_name(text) else {
      return Ok(None);
    };
    let rtx = self.database.begin_read()?;
    let Some(table) = ni_table(&rtx, NI_NAME_TO_REGISTRATION)? else {
      return Ok(None);
    };
    let Some(registration) = table.get(name.as_str())?.map(|value| value.value()) else {
      return Ok(None);
    };
    Ok(self.ni_set(registration)?.map(|(_, site)| (site, true)))
  }

  fn ni_site_children(
    &self,
    root: InscriptionId,
  ) -> Result<Option<(InscriptionEntry, Vec<NiInscription>)>> {
    let Some(entry) = self.get_inscription_entry(root)? else {
      return Ok(None);
    };
    let children = self.ni_children(entry.sequence_number)?;
    Ok(Some((entry, children)))
  }

  /// GET /ni/api/site/<root>[?v=n|?h=height]: every version, the one the pin selects, and the names pointing at it.
  pub fn ni_site(&self, root: &str, pin: Pin) -> Result<Option<SiteInfo>> {
    if !op::is_inscription_id(root) {
      return Ok(None);
    }
    let Some((entry, children)) = self.ni_site_children(root.parse()?)? else {
      return Ok(None);
    };
    let versions = op::list_versions(&children, op_child);
    if versions.is_empty() {
      return Ok(None);
    }
    let version = op::select_version(&versions, pin, height_of).map(|v| version_info(&v));
    Ok(Some(SiteInfo {
      root: entry.id,
      owner: self.ni_owner(entry.sequence_number)?,
      names: self
        .ni_name_sites()?
        .by_site
        .get(&entry.id)
        .cloned()
        .unwrap_or_default(),
      versions: versions
        .iter()
        .map(|v| SiteVersionBrief {
          id: v.child.entry.id,
          number: v.number,
          height: v.child.entry.height,
          message: match v.child.op.as_deref() {
            Some(Op::Commit { message, .. }) => message.clone(),
            _ => None,
          },
        })
        .collect(),
      version,
    }))
  }

  /// GET /ni/api/owner/<address>: the names, site roots and rings an address holds now. None without an address
  /// index.
  pub fn ni_holdings(&self, address: &Address) -> Result<Option<OwnerInfo>> {
    if !self.has_address_index() {
      return Ok(None);
    }
    let mut outputs = self.get_address_info(address)?;
    outputs.sort();
    let inscriptions = self.get_inscriptions_for_outputs(&outputs)?;
    let mut info = OwnerInfo {
      address: address.to_string(),
      names: Vec::new(),
      sites: Vec::new(),
      rings: Vec::new(),
      indexed: inscriptions.is_some(),
    };
    for id in inscriptions.unwrap_or_default() {
      let Some(entry) = self.get_inscription_entry(id)? else {
        continue;
      };
      let sequence_number = entry.sequence_number;
      match self.ni_kind(sequence_number)? {
        Some(kind::NAME) => {
          if let Some(Op::Name { name }) = self.ni_inscription(entry)?.op.as_deref()
            && self
              .ni_registration(name)?
              .is_some_and(|winner| winner.entry.id == id)
          {
            info.names.push(OwnedName {
              name: name.clone(),
              id,
            });
          }
        }
        Some(kind::RING) => info.rings.push(id),
        _ => {}
      }
      if self.ni_head(sequence_number)?.is_some() {
        info.sites.push(id);
      }
    }
    Ok(Some(info))
  }

  /// The inscription that serves /ni/<name or root>[@pin]/<path>. A name's site may be a plain inscription rather
  /// than a root with versions: then only its own address, with no pin and no path, serves it. HEAD is NI_HEADS's;
  /// a pin reads the site's versions.
  pub fn ni_file(&self, text: &str, pin: Pin, path: &str) -> Result<Option<NiFile>> {
    let Some((root, by_name)) = self.ni_target(text)? else {
      return Ok(None);
    };
    let version = match (self.get_inscription_entry(root)?, pin) {
      (None, _) => None,
      (Some(entry), Pin::Head) => self.ni_head(entry.sequence_number)?.map(|head| head.commit),
      (Some(entry), pin) => {
        let children = self.ni_children(entry.sequence_number)?;
        let versions = op::list_versions(&children, op_child);
        if versions.is_empty() {
          None
        } else {
          let Some(version) = op::select_version(&versions, pin, height_of) else {
            return Ok(None);
          };
          Some(version.child.entry.sequence_number)
        }
      }
    };
    let Some(version) = version else {
      return Ok((pin == Pin::Head && path.is_empty()).then_some(NiFile {
        id: root,
        immutable: false,
      }));
    };
    let commit = self.ni_inscription(self.ni_entry(version)?)?;
    let Some(op) = commit.op.as_deref() else {
      bail!("can't read commit {}", commit.entry.id);
    };
    let Some(file) = op::file_path(op, &commit.entry.id.to_string(), path) else {
      return Ok(None);
    };
    let tip = self.block_height()?.map(|height| u64::from(height.n()));
    let immutable = !by_name
      && match pin {
        Pin::Head => false,
        Pin::Version(_) => true,
        Pin::Height(h) => tip.is_some_and(|tip| h <= tip),
      };
    Ok(Some(NiFile {
      id: file.parse()?,
      immutable,
    }))
  }
}

// For explorer pages: newest names, a name's history, and what an inscription is to NI.

/// A registered name and its winning registration.
#[derive(Debug, Serialize)]
pub struct NameBrief {
  pub name: String,
  #[serde(flatten)]
  pub brief: Brief,
}

/// What an inscription is to NI, one line each on its explorer page.
#[derive(Debug, PartialEq)]
pub enum Role {
  /// a `name` op and how it fared
  Registration { name: String, outcome: Outcome },
  /// a `set` op of a winning registration; `current` when no newer one replaced it
  Points {
    name: String,
    site: String,
    current: bool,
  },
  /// a `commit` op: version `number` of the site at `root`, and its files changed since the version before
  Version {
    root: Brief,
    number: u64,
    message: Option<String>,
    changes: Vec<Change>,
  },
  /// an inscription with `commit` children
  Site { versions: usize },
  /// a ring, or an update of the ring `ring`
  Ring {
    ring: InscriptionId,
    title: String,
    members: usize,
    update: bool,
  },
  /// a valid op that doesn't count, and why
  NotCounted { op: &'static str, why: String },
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
  /// the name's first inscription: it holds the name for good
  Won,
  /// an earlier inscription has the name
  Lost(Brief),
}

#[derive(Debug, PartialEq)]
pub enum Change {
  Added(String),
  Changed(String),
  Removed(String),
}

/// What an op is, in plain words.
fn label(op: &Op) -> &'static str {
  match op {
    Op::Name { .. } => "Name registration",
    Op::Set { .. } => "Name pointer",
    Op::Commit { .. } => "Site version",
    Op::Ring { .. } => "Webring",
    Op::Sign { .. } => "Guestbook entry",
    Op::Guestbook { .. } => "Guestbook rules",
  }
}

/// The files a version added, changed and removed, by path.
fn changes(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Vec<Change> {
  let mut changes = Vec::new();
  for (path, id) in after {
    match before.get(path) {
      None => changes.push(Change::Added(path.clone())),
      Some(old) if old != id => changes.push(Change::Changed(path.clone())),
      Some(_) => {}
    }
  }
  for path in before.keys().filter(|path| !after.contains_key(*path)) {
    changes.push(Change::Removed(path.clone()));
  }
  changes
}

impl Index {
  /// The `n` newest registrations, by inscription.
  pub fn ni_newest_names(&self, n: usize) -> Result<Vec<NameBrief>> {
    let mut names = {
      let rtx = self.database.begin_read()?;
      let Some(table) = ni_table(&rtx, NI_NAME_TO_REGISTRATION)? else {
        return Ok(Vec::new());
      };
      table
        .iter()?
        .map(|entry| {
          let (name, registration) = entry?;
          Ok((name.value().to_owned(), registration.value()))
        })
        .collect::<Result<Vec<(String, u32)>>>()?
    };
    names.sort_by_key(|(_, registration)| cmp::Reverse(*registration));
    names
      .into_iter()
      .take(n)
      .map(|(name, registration)| {
        let entry = self.ni_entry(registration)?;
        Ok(NameBrief {
          name,
          brief: Brief {
            id: entry.id,
            number: entry.inscription_number,
            height: entry.height,
          },
        })
      })
      .collect()
  }

  /// Every `set` of a name's registration, newest first; the first is the one that counts. Its other children (its
  /// signs) are passed over by kind, without reading them.
  pub fn ni_name_history(&self, name: &NameInfo) -> Result<Vec<NameSet>> {
    let sets = {
      let rtx = self.database.begin_read()?;
      let Some(ops) = ni_table(&rtx, NI_OPS)? else {
        return Ok(Vec::new());
      };
      let children = rtx.open_multimap_table(SEQUENCE_NUMBER_TO_CHILDREN)?;
      let mut sets = Vec::new();
      for child in children.get(name.sequence_number)?.rev() {
        let child = child?.value();
        if ops.get(child)?.map(|value| value.value().0) == Some(kind::SET) {
          sets.push(child);
        }
      }
      sets
    };
    sets
      .into_iter()
      .filter_map(|set| {
        let child = match self
          .ni_entry(set)
          .and_then(|entry| self.ni_inscription(entry))
        {
          Ok(child) => child,
          Err(err) => return Some(Err(err)),
        };
        match child.op.as_deref() {
          Some(Op::Set { site, records }) => Some(Ok(NameSet {
            brief: child.brief(),
            site: site.clone(),
            records: records.iter().flatten().cloned().collect(),
          })),
          _ => None,
        }
      })
      .collect()
  }

  /// What an inscription is to NI: the op it carries and how it counts, and whether it is a site root.
  pub fn ni_roles(&self, id: InscriptionId, inscription: &Inscription) -> Result<Vec<Role>> {
    if self.ni().is_none() {
      return Ok(Vec::new());
    }
    let Some(entry) = self.get_inscription_entry(id)? else {
      return Ok(Vec::new());
    };
    let this = self.ni_inscription(entry)?;
    let sequence_number = this.entry.sequence_number;
    let mut roles = Vec::new();

    match this.op.as_deref() {
      None => {
        if let Some(op) = op::inscription_op(inscription) {
          // the one way a valid op doesn't count
          roles.push(Role::NotCounted {
            op: label(&op),
            why: "it is unbound".into(),
          });
        }
      }
      Some(Op::Name { name }) => {
        let outcome = match self.ni_registration(name)? {
          Some(winner) if winner.entry.sequence_number != sequence_number => {
            Outcome::Lost(winner.brief())
          }
          _ => Outcome::Won,
        };
        roles.push(Role::Registration {
          name: name.clone(),
          outcome,
        });
      }
      Some(Op::Set { site, .. }) => {
        let mut role = Role::NotCounted {
          op: "Name pointer",
          why: "its parent is not a name's winning registration".into(),
        };
        for parent in &this.entry.parents {
          let parent = self.ni_inscription(self.ni_entry(*parent)?)?;
          if let Some(Op::Name { name }) = parent.op.as_deref()
            && self
              .ni_registration(name)?
              .is_some_and(|winner| winner.entry.id == parent.entry.id)
          {
            let newest = self.ni_set(parent.entry.sequence_number)?;
            role = Role::Points {
              name: name.clone(),
              site: site.clone(),
              current: newest.is_some_and(|(newest, _)| newest == sequence_number),
            };
            break;
          }
        }
        roles.push(role);
      }
      Some(Op::Commit { message, .. }) => {
        let mut role = Role::NotCounted {
          op: "Site version",
          why: "it is not a child of a site root".into(),
        };
        for parent in &this.entry.parents {
          let children = self.ni_children(*parent)?;
          let versions = op::list_versions(&children, op_child);
          let Some(i) = versions
            .iter()
            .position(|version| version.child.entry.id == id)
          else {
            continue;
          };
          let tree = |i: usize| version_info(&versions[i]).tree;
          let before = i.checked_sub(1).map(tree).unwrap_or_default();
          role = Role::Version {
            root: self.ni_inscription(self.ni_entry(*parent)?)?.brief(),
            number: versions[i].number,
            message: message.clone(),
            changes: changes(&before, &tree(i)),
          };
          break;
        }
        roles.push(role);
      }
      Some(Op::Ring { title, members }) => {
        if let Some(state) = self.ni_ring_state(sequence_number)? {
          roles.push(Role::Ring {
            ring: id,
            title: state.title,
            members: state.members.len(),
            update: false,
          });
        } else {
          for parent in &this.entry.parents {
            if self.ni_ring_state(*parent)?.is_some() {
              roles.push(Role::Ring {
                ring: self.ni_entry(*parent)?.id,
                title: title.clone(),
                members: members.len(),
                update: true,
              });
              break;
            }
          }
        }
      }
      // a guestbook's entries and rules are in /ni/api/guestbook (browse.rs), not on the explorer yet
      Some(Op::Sign { .. } | Op::Guestbook { .. }) => {}
    }

    if let Some(head) = self.ni_head(sequence_number)? {
      roles.push(Role::Site {
        versions: usize::try_from(head.versions).unwrap(),
      });
    }

    Ok(roles)
  }
}

#[cfg(test)]
mod tests;
