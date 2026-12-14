// LTC-20: fungible tokens written as inscriptions (`{"p":"ltc-20","op":"deploy"|"mint"|"transfer",…}`), BRC-20's
// scheme on Litecoin. Nothing on the chain says what a token balance is: an indexer does, and two indexers that read
// the messages differently disagree about who holds what. So this one reads them exactly as ord20-indexer does
// (github.com/ynohtna92/ord20-indexer, by the author of ord-litecoin, whose explorer is ordinalslite.com), quirks
// included, and a balance here is the balance there. Its rules, as its indexer.rs keeps them:
//
//   which      from the block after 2,465,225 on mainnet (its START_BLOCK); a blessed inscription (number above 0)
//              whose content type contains `text/plain` or `application/json`, whose body is one JSON object with
//              text `p`, `op` and `tick` (and `max`, `lim`, `amt` numbers or numeric text, `dec` a whole number),
//              and whose `p` contains `ltc-20`. The tick is kept lowercase.
//   who        a message speaks for the first address among its reveal transaction's outputs, outputs that have
//              none (OP_RETURN) skipped: not where the inscription lands. An output with no address at all is "".
//   deploy     the first of a tick wins; its tick is 4 bytes, `dec` 0 to 18 (18 unsaid), `max` above 0 and at most
//              i64::MAX, `lim` not below 0 (0 or unsaid: no limit per mint).
//   mint       `amt` above 0 with no more decimals than the token's, at most `lim`; while the supply isn't used up,
//              and the last mint gets what is left. Credited to the message's address.
//   transfer   `amt` above 0, no more decimals than the token's, from an address that has a balance row and as much
//              available: moved from available to transferable, and the inscription carries it. The first time the
//              inscription's genesis output (its id's txid and index, as `txid:index`) is spent, it lands: at input
//              0, in output 0; at any other input, in the first output whose values add up past the values of the
//              inputs before it. That output's address (in the list without OP_RETURNs, so the index can slip)
//              gets the amount as available; past the last output, or with no address there, the sender does.
//   holders    counted as it counts them: +1 for a new balance row, and on a transfer +1 for a receiver whose row is
//              empty and -1 for a sender left with nothing. A mint into an emptied row adds no holder, and a
//              transfer to oneself that leaves nothing available takes one away. Kept as it is, so counts agree.
//
// Two differences, both where it would fail: a number too long for Postgres' NUMERIC (more than 131,072 digits
// before the point or 16,383 after) is a message it could not store, so it is skipped here too (and a stranger
// can't make this index write a gigabyte of zeros); and where it would stop on a missing address (unwrap), the
// sender is credited.
//
//   NI_LTC20_TOKENS     tick → its deploy, numbers and counts
//   NI_LTC20_DEPLOYS    the deploy's sequence number → tick, the tokens in the order deployed
//   NI_LTC20_BALANCES   (address, tick) → available, transferable
//   NI_LTC20_TRANSFERS  a valid transfer's genesis output → what it carries, until it is first spent
//
// Amounts are kept as their decimal text, exact: the reference does its sums in arbitrary precision.

use {
  super::*,
  bigdecimal::{BigDecimal, Zero},
  std::str::FromStr,
};

define_table! { NI_LTC20_TOKENS, &str, TokenValue }
define_table! { NI_LTC20_DEPLOYS, u32, &str }
define_table! { NI_LTC20_BALANCES, (&str, &str), (&str, &str) }
define_table! { NI_LTC20_TRANSFERS, &OutPointValue, (u32, &str, &str, &str) }

/// NI_LTC20_TOKENS: the deploy's sequence number and height, max, lim, dec, minted, holders, transfers, mints.
type TokenValue = TokenRow<'static>;
type TokenRow<'a> = (u32, u32, &'a str, &'a str, u8, &'a str, i64, u64, u64);

/// The reference starts after this block on mainnet (its START_BLOCK): nothing before it counts.
const MAINNET_START: u32 = 2_465_225;
const PROTOCOL: &str = "ltc-20";
/// Postgres' NUMERIC, where the reference keeps every number: digits before the point, and after.
const MOST_WHOLE_DIGITS: i64 = 131_072;
const MOST_DECIMALS: i64 = 16_383;

/// A message as the reference reads one (its Ord20): these fields, of these types, or not a message.
#[derive(Deserialize)]
struct Message {
  p: String,
  op: String,
  tick: String,
  max: Option<BigDecimal>,
  lim: Option<BigDecimal>,
  amt: Option<BigDecimal>,
  dec: Option<i32>,
}

/// A token, as the API gives it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ltc20Token {
  pub tick: String,
  /// the deploy
  pub id: InscriptionId,
  pub number: i32,
  pub height: u32,
  pub time: u32,
  pub max: String,
  /// 0: no limit per mint
  pub lim: String,
  pub dec: u8,
  pub minted: String,
  pub holders: i64,
  pub transfers: u64,
  pub mints: u64,
}

/// Tokens, newest deploy first, and whether there are more.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ltc20Page {
  pub tokens: Vec<Ltc20Token>,
  pub more: bool,
}

/// What one address holds of one token.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ltc20Balance {
  pub tick: String,
  pub available: String,
  /// written into transfer inscriptions not yet sent
  pub transferable: String,
  pub total: String,
}

/// A valid transfer inscription not yet sent: what it carries, from whom, on the output it was made on (the first spend
/// of that output sends it, index_block).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ltc20Transfer {
  pub outpoint: OutPoint,
  pub inscription: InscriptionId,
  pub number: i32,
  pub tick: String,
  pub amount: String,
  pub sender: String,
}

/// A token's row, owned.
struct Token {
  sequence_number: u32,
  height: u32,
  max: BigDecimal,
  lim: BigDecimal,
  dec: u8,
  minted: BigDecimal,
  holders: i64,
  transfers: u64,
  mints: u64,
}

impl Token {
  fn load(value: TokenRow<'_>) -> Self {
    let (sequence_number, height, max, lim, dec, minted, holders, transfers, mints) = value;
    Self {
      sequence_number,
      height,
      max: number(max),
      lim: number(lim),
      dec,
      minted: number(minted),
      holders,
      transfers,
      mints,
    }
  }
}

/// Text this index wrote back as a number.
fn number(text: &str) -> BigDecimal {
  BigDecimal::from_str(text).unwrap_or_default()
}

/// Whether Postgres' NUMERIC would store it (its digits counted from its bits, to within one).
fn storable(value: &BigDecimal) -> bool {
  let (int, scale) = value.as_bigint_and_exponent();
  let digits = i64::try_from(int.magnitude().bits() * 30_103 / 100_000 + 1).unwrap_or(i64::MAX);
  scale <= MOST_DECIMALS && digits.saturating_sub(scale) <= MOST_WHOLE_DIGITS
}

/// The reference's bigdecimal_fractional_count: decimals that aren't trailing zeros.
fn decimals(value: &BigDecimal) -> u32 {
  if value.fractional_digit_count() <= 0 {
    return 0;
  }
  let text = value.to_string().trim_end_matches('0').to_string();
  match text.find('.') {
    Some(point) => u32::try_from(text.len() - point - 1).unwrap_or(u32::MAX),
    None => 0,
  }
}

/// The block's tables, open.
struct Tables<'a> {
  tokens: Table<'a, &'static str, TokenValue>,
  deploys: Table<'a, u32, &'static str>,
  balances: Table<'a, (&'static str, &'static str), (&'static str, &'static str)>,
  transfers: Table<'a, &'static OutPointValue, (u32, &'static str, &'static str, &'static str)>,
}

impl Tables<'_> {
  fn token(&self, tick: &str) -> Result<Option<Token>> {
    Ok(
      self
        .tokens
        .get(tick)?
        .map(|value| Token::load(value.value())),
    )
  }

  fn put_token(&mut self, tick: &str, token: &Token) -> Result {
    let (max, lim, minted) = (
      token.max.to_string(),
      token.lim.to_string(),
      token.minted.to_string(),
    );
    self.tokens.insert(
      tick,
      (
        token.sequence_number,
        token.height,
        max.as_str(),
        lim.as_str(),
        token.dec,
        minted.as_str(),
        token.holders,
        token.transfers,
        token.mints,
      ),
    )?;
    Ok(())
  }

  /// An address's row for a token: available and transferable, or None when it has none.
  fn balance(&self, address: &str, tick: &str) -> Result<Option<(BigDecimal, BigDecimal)>> {
    Ok(self.balances.get((address, tick))?.map(|value| {
      let (available, transferable) = value.value();
      (number(available), number(transferable))
    }))
  }

  fn put_balance(
    &mut self,
    address: &str,
    tick: &str,
    available: &BigDecimal,
    transferable: &BigDecimal,
  ) -> Result {
    let (available, transferable) = (available.to_string(), transferable.to_string());
    self
      .balances
      .insert((address, tick), (available.as_str(), transferable.as_str()))?;
    Ok(())
  }
}

/// Where a spent input's sat lands, as the reference works it out: output 0 from input 0; from another input, the
/// first output whose values add up past the inputs' before it; past them all, `outputs.len()`.
fn landing(input: usize, before: u64, outputs: &[TxOut]) -> usize {
  if input == 0 {
    return 0;
  }
  let mut sum = 0;
  for (vout, output) in outputs.iter().enumerate() {
    sum += output.value.to_sat();
    if sum > before {
      return vout;
    }
  }
  outputs.len()
}

/// The updater's hook, after ord and NI's ops have seen the block: every LTC-20 message and every transfer that
/// lands, in the block's order (a transaction's spends before its own inscriptions, as the reference goes).
pub(super) fn index_block(
  index: &Index,
  wtx: &WriteTransaction,
  block: &updater::BlockData,
  height: u32,
  input_values: &[Vec<u64>],
  envelopes: &[(Txid, Vec<ParsedEnvelope>)],
  id_to_sequence_number: &Table<'_, InscriptionIdValue, u32>,
) -> Result {
  let chain = index.settings.chain();
  if chain == Chain::Mainnet && height <= MAINNET_START {
    return Ok(());
  }
  let mut tables = Tables {
    tokens: wtx.open_table(NI_LTC20_TOKENS)?,
    deploys: wtx.open_table(NI_LTC20_DEPLOYS)?,
    balances: wtx.open_table(NI_LTC20_BALANCES)?,
    transfers: wtx.open_table(NI_LTC20_TRANSFERS)?,
  };
  let entries = wtx.open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?;
  let mut envelopes = envelopes.iter().peekable();
  for (offset, (tx, txid)) in block.txdata.iter().enumerate() {
    // the addresses of its outputs that have one, worked out once and only when asked
    let mut addresses: Option<Vec<String>> = None;
    let mut addresses_of = |tx: &Transaction| -> Vec<String> {
      addresses
        .get_or_insert_with(|| {
          tx.output
            .iter()
            .filter_map(|output| chain.address_from_script(&output.script_pubkey).ok())
            .map(|address| address.to_string())
            .collect()
        })
        .clone()
    };

    let values = input_values
      .get(offset)
      .map(Vec::as_slice)
      .unwrap_or_default();
    let mut before = 0u64;
    for (i, input) in tx.input.iter().enumerate() {
      let key = input.previous_output.store();
      let pending = tables.transfers.remove(&key)?.map(|value| {
        let (_, tick, amount, sender) = value.value();
        (tick.to_string(), number(amount), sender.to_string())
      });
      if let Some((tick, amount, sender)) = pending {
        let vout = landing(i, before, &tx.output);
        let receiver = match vout < tx.output.len() {
          true => addresses_of(tx)
            .get(vout)
            .cloned()
            .unwrap_or_else(|| sender.clone()),
          false => sender.clone(),
        };
        land(&mut tables, &tick, &amount, &sender, &receiver)?;
      }
      before += values.get(i).copied().unwrap_or(0);
    }

    let Some((_, inscribed)) = envelopes.next_if(|(id, _)| id == txid) else {
      continue;
    };
    for (i, envelope) in inscribed.iter().enumerate() {
      let id = InscriptionId {
        txid: *txid,
        index: u32::try_from(i).unwrap(),
      };
      let Some(sequence_number) = id_to_sequence_number.get(&id.store())?.map(|v| v.value()) else {
        continue;
      };
      let Some(entry) = entries.get(sequence_number)? else {
        continue;
      };
      if InscriptionEntry::load(entry.value()).inscription_number <= 0 {
        continue;
      }
      let inscription = &envelope.payload;
      let (Some(content_type), Some(body)) = (inscription.content_type(), inscription.body())
      else {
        continue;
      };
      if !content_type.contains("text/plain") && !content_type.contains("application/json") {
        continue;
      }
      let Ok(message) = serde_json::from_str::<Message>(&String::from_utf8_lossy(body)) else {
        continue;
      };
      if !message.p.contains(PROTOCOL)
        || ![&message.max, &message.lim, &message.amt]
          .into_iter()
          .flatten()
          .all(storable)
      {
        continue;
      }
      let address = addresses_of(tx).first().cloned().unwrap_or_default();
      let tick = message.tick.to_lowercase();
      match message.op.as_str() {
        "deploy" => deploy(&mut tables, &tick, &message, sequence_number, height)?,
        "mint" => mint(&mut tables, &tick, &message, &address)?,
        "transfer" if message.amt.is_some() => {
          if let Some(amount) = inscribe_transfer(&mut tables, &tick, &message, &address)? {
            let amount = amount.to_string();
            let genesis = OutPoint {
              txid: *txid,
              vout: id.index,
            };
            tables.transfers.insert(
              &genesis.store(),
              (
                sequence_number,
                tick.as_str(),
                amount.as_str(),
                address.as_str(),
              ),
            )?;
          }
        }
        _ => {}
      }
    }
  }
  Ok(())
}

fn deploy(
  tables: &mut Tables,
  tick: &str,
  message: &Message,
  sequence_number: u32,
  height: u32,
) -> Result {
  if tables.tokens.get(tick)?.is_some() {
    return Ok(());
  }
  let dec = message.dec.unwrap_or(18);
  if !(0..=18).contains(&dec) || tick.len() != 4 {
    return Ok(());
  }
  let max = message.max.clone().unwrap_or_default();
  let lim = message.lim.clone().unwrap_or_default();
  if max <= BigDecimal::zero() || max > BigDecimal::from(i64::MAX) || lim < BigDecimal::zero() {
    return Ok(());
  }
  tables.put_token(
    tick,
    &Token {
      sequence_number,
      height,
      max,
      lim,
      dec: u8::try_from(dec).unwrap(),
      minted: BigDecimal::zero(),
      holders: 0,
      transfers: 0,
      mints: 0,
    },
  )?;
  tables.deploys.insert(sequence_number, tick)?;
  Ok(())
}

fn mint(tables: &mut Tables, tick: &str, message: &Message, address: &str) -> Result {
  let Some(mut token) = tables.token(tick)? else {
    return Ok(());
  };
  let amount = message.amt.clone().unwrap_or_default();
  if amount <= BigDecimal::zero() || decimals(&amount) > u32::from(token.dec) {
    return Ok(());
  }
  if !(token.lim.is_zero() || token.lim >= amount) || token.max == token.minted {
    return Ok(());
  }
  let mut minted = amount.clone();
  let mut supply = &token.minted + &amount;
  if supply > token.max {
    minted = &amount - (&supply - &token.max);
    supply = token.max.clone();
  }
  token.minted = supply;
  token.mints += 1;
  match tables.balance(address, tick)? {
    Some((available, transferable)) => {
      tables.put_balance(address, tick, &(available + &minted), &transferable)?;
    }
    None => {
      token.holders += 1;
      tables.put_balance(address, tick, &minted, &BigDecimal::zero())?;
    }
  }
  tables.put_token(tick, &token)
}

/// A transfer inscribed: the amount it carries when it is valid, moved from available to transferable.
fn inscribe_transfer(
  tables: &mut Tables,
  tick: &str,
  message: &Message,
  address: &str,
) -> Result<Option<BigDecimal>> {
  let Some(token) = tables.token(tick)? else {
    return Ok(None);
  };
  let Some((available, transferable)) = tables.balance(address, tick)? else {
    return Ok(None);
  };
  let Some(amount) = message.amt.clone() else {
    return Ok(None);
  };
  if amount <= BigDecimal::zero() || decimals(&amount) > u32::from(token.dec) || available < amount
  {
    return Ok(None);
  }
  tables.put_balance(
    address,
    tick,
    &(available - &amount),
    &(transferable + &amount),
  )?;
  Ok(Some(amount))
}

/// A valid transfer's inscription spent for the first time: the amount lands with the receiver.
fn land(
  tables: &mut Tables,
  tick: &str,
  amount: &BigDecimal,
  sender: &str,
  receiver: &str,
) -> Result {
  let mut change = 0;
  let (receiver_available, receiver_transferable) = match tables.balance(receiver, tick)? {
    Some((available, transferable)) => {
      if available.is_zero() && transferable.is_zero() {
        change = 1;
      }
      (available, transferable)
    }
    None => {
      tables.put_balance(receiver, tick, &BigDecimal::zero(), &BigDecimal::zero())?;
      change = 1;
      (BigDecimal::zero(), BigDecimal::zero())
    }
  };
  let Some((sender_available, sender_transferable)) = tables.balance(sender, tick)? else {
    return Ok(());
  };
  let sender_transferable = sender_transferable - amount;
  let receiver_available = receiver_available + amount;
  if sender_available.is_zero() && sender_transferable.is_zero() {
    change -= 1;
  }
  if sender == receiver {
    tables.put_balance(sender, tick, &receiver_available, &sender_transferable)?;
  } else {
    tables.put_balance(sender, tick, &sender_available, &sender_transferable)?;
    tables.put_balance(receiver, tick, &receiver_available, &receiver_transferable)?;
  }
  if let Some(mut token) = tables.token(tick)? {
    token.holders += change;
    token.transfers += 1;
    tables.put_token(tick, &token)?;
  }
  Ok(())
}

/// Plain decimal text, as people read a number: no trailing zeros after the point.
fn plain(text: &str) -> String {
  let value = number(text).normalized();
  if value.fractional_digit_count() < 0 {
    return value.with_scale(0).to_string();
  }
  value.to_string()
}

impl Index {
  fn ltc20_token(
    &self,
    rtx: &redb::ReadTransaction,
    tick: &str,
    token: &Token,
  ) -> Result<Ltc20Token> {
    let entry = InscriptionEntry::load(
      rtx
        .open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?
        .get(token.sequence_number)?
        .unwrap()
        .value(),
    );
    Ok(Ltc20Token {
      tick: tick.into(),
      id: entry.id,
      number: entry.inscription_number,
      height: token.height,
      time: entry.timestamp,
      max: plain(&token.max.to_string()),
      lim: plain(&token.lim.to_string()),
      dec: token.dec,
      minted: plain(&token.minted.to_string()),
      holders: token.holders,
      transfers: token.transfers,
      mints: token.mints,
    })
  }

  /// LTC-20 tokens, newest deploy first, below `before` (a tick); None without NI.
  pub fn ni_ltc20_tokens(
    &self,
    before: Option<&str>,
    limit: usize,
  ) -> Result<Option<Result<Ltc20Page, BadCursor>>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let rtx = self.database.begin_read()?;
    let mut page = Ltc20Page::default();
    let (Some(tokens), Some(deploys)) = (
      ni_table(&rtx, NI_LTC20_TOKENS)?,
      ni_table(&rtx, NI_LTC20_DEPLOYS)?,
    ) else {
      return Ok(Some(match before {
        Some(_) => Err(BadCursor),
        None => Ok(page),
      }));
    };
    let below = match before {
      None => u32::MAX,
      Some(tick) => match tokens.get(tick.to_lowercase().as_str())? {
        Some(token) => token.value().0,
        None => return Ok(Some(Err(BadCursor))),
      },
    };
    for deploy in deploys.range(..below)?.rev() {
      let (_, tick) = deploy?;
      if page.tokens.len() == limit {
        page.more = true;
        break;
      }
      let tick = tick.value();
      if let Some(token) = tokens.get(tick)?.map(|token| Token::load(token.value())) {
        page.tokens.push(self.ltc20_token(&rtx, tick, &token)?);
      }
    }
    Ok(Some(Ok(page)))
  }

  /// One LTC-20 token by its tick (any case); None without NI, Some(None) when nobody deployed it.
  pub fn ni_ltc20(&self, tick: &str) -> Result<Option<Option<Ltc20Token>>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let rtx = self.database.begin_read()?;
    let Some(tokens) = ni_table(&rtx, NI_LTC20_TOKENS)? else {
      return Ok(Some(None));
    };
    let tick = tick.to_lowercase();
    let Some(token) = tokens
      .get(tick.as_str())?
      .map(|token| Token::load(token.value()))
    else {
      return Ok(Some(None));
    };
    Ok(Some(Some(self.ltc20_token(&rtx, &tick, &token)?)))
  }

  /// What an address holds of each LTC-20 token, tokens it holds nothing of left out; None without NI.
  /// The valid transfer inscription not yet sent on `outpoint`: None without NI, Some(None) for none there.
  pub fn ni_ltc20_transfer(&self, outpoint: OutPoint) -> Result<Option<Option<Ltc20Transfer>>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let rtx = self.database.begin_read()?;
    let Some(transfers) = ni_table(&rtx, NI_LTC20_TRANSFERS)? else {
      return Ok(Some(None));
    };
    let Some(value) = transfers.get(&outpoint.store())? else {
      return Ok(Some(None));
    };
    Ok(Some(Some(ltc20_transfer(&rtx, outpoint, value.value())?)))
  }

  /// Every valid transfer inscription `address` made and has not sent yet, at most `limit`: None without NI. It
  /// reads the whole table, which holds only transfers not yet sent.
  pub fn ni_ltc20_transfers(
    &self,
    address: &str,
    limit: usize,
  ) -> Result<Option<Vec<Ltc20Transfer>>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let rtx = self.database.begin_read()?;
    let Some(transfers) = ni_table(&rtx, NI_LTC20_TRANSFERS)? else {
      return Ok(Some(Vec::new()));
    };
    let mut found = Vec::new();
    for row in transfers.iter()? {
      let (key, value) = row?;
      if value.value().3 != address {
        continue;
      }
      found.push(ltc20_transfer(
        &rtx,
        OutPoint::load(*key.value()),
        value.value(),
      )?);
      if found.len() >= limit {
        break;
      }
    }
    Ok(Some(found))
  }

  pub fn ni_ltc20_balances(&self, address: &str) -> Result<Option<Vec<Ltc20Balance>>> {
    if self.ni().is_none() {
      return Ok(None);
    }
    let rtx = self.database.begin_read()?;
    let Some(balances) = ni_table(&rtx, NI_LTC20_BALANCES)? else {
      return Ok(Some(Vec::new()));
    };
    let mut held = Vec::new();
    for row in balances.range((address, "")..)? {
      let (key, value) = row?;
      let (owner, tick) = key.value();
      if owner != address {
        break;
      }
      let (available, transferable) = value.value();
      let total = number(available) + number(transferable);
      if total.is_zero() {
        continue;
      }
      held.push(Ltc20Balance {
        tick: tick.into(),
        available: plain(available),
        transferable: plain(transferable),
        total: plain(&total.to_string()),
      });
    }
    Ok(Some(held))
  }
}

/// A transfer's row, with its inscription's id and number.
fn ltc20_transfer(
  rtx: &redb::ReadTransaction,
  outpoint: OutPoint,
  (sequence_number, tick, amount, sender): (u32, &str, &str, &str),
) -> Result<Ltc20Transfer> {
  let entry = InscriptionEntry::load(
    rtx
      .open_table(SEQUENCE_NUMBER_TO_INSCRIPTION_ENTRY)?
      .get(sequence_number)?
      .unwrap()
      .value(),
  );
  Ok(Ltc20Transfer {
    outpoint,
    inscription: entry.id,
    number: entry.inscription_number,
    tick: tick.into(),
    amount: plain(amount),
    sender: sender.into(),
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  fn outputs(values: &[u64]) -> Vec<TxOut> {
    values
      .iter()
      .map(|value| TxOut {
        value: Amount::from_sat(*value),
        script_pubkey: ScriptBuf::new(),
      })
      .collect()
  }

  #[test]
  fn lands_as_the_reference_works_it_out() {
    // its own tests: calculate_ordinal_position
    let three = outputs(&[10, 5, 20]);
    assert_eq!(landing(1, 10, &three), 1);
    assert_eq!(landing(1, 0, &three), 0);
    assert_eq!(landing(1, 40, &three), 3);
    // input 0 is output 0, whatever the values
    assert_eq!(landing(0, 40, &three), 0);
  }

  #[test]
  fn counts_decimals_as_the_reference_does() {
    for (text, count) in [
      ("1", 0),
      ("1.50", 1),
      ("0.000", 0),
      ("100.0", 0),
      ("1e3", 0),
      ("1.25e-2", 4),
    ] {
      assert_eq!(decimals(&number(text)), count, "{text}");
    }
  }

  #[test]
  fn reads_a_message_as_the_reference_does() {
    let read = |text: &str| serde_json::from_str::<Message>(text).ok();
    let mint = read(r#"{"p":"ltc-20","op":"mint","tick":"LITE","amt":"1000"}"#).unwrap();
    assert_eq!(
      (mint.op.as_str(), mint.tick.to_lowercase().as_str()),
      ("mint", "lite")
    );
    assert_eq!(mint.amt, Some(number("1000")));
    // numbers as numbers, too
    assert_eq!(
      read(r#"{"p":"ltc-20","op":"mint","tick":"lite","amt":5}"#)
        .unwrap()
        .amt,
      Some(number("5"))
    );
    // a field of another type, a missing tick, a repeated field: no message
    assert!(read(r#"{"p":"ltc-20","op":"deploy","tick":"lite","max":"1","dec":"8"}"#).is_none());
    assert!(read(r#"{"p":"ltc-20","op":"mint","amt":"1"}"#).is_none());
    assert!(read(r#"{"p":"ltc-20","op":"mint","op":"deploy","tick":"lite"}"#).is_none());
    // `p` only has to contain the protocol
    assert!(
      read(r#"{"p":"xltc-20x","op":"mint","tick":"lite"}"#)
        .unwrap()
        .p
        .contains(PROTOCOL)
    );
  }

  #[test]
  fn refuses_numbers_postgres_could_not_keep() {
    assert!(storable(&number("21000000")));
    assert!(storable(&number("0.000000000000000001")));
    assert!(!storable(&number("1e-20000")));
    assert!(!storable(&number("1e200000")));
  }

  #[test]
  fn writes_numbers_plainly() {
    assert_eq!(plain("1000.000"), "1000");
    assert_eq!(plain("2.50"), "2.5");
    assert_eq!(plain("0"), "0");
    assert_eq!(plain(&number("1e3").to_string()), "1000");
  }
}
