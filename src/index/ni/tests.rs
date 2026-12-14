use {super::*, crate::index::testing::Context};

fn name_witness(name: &str) -> Witness {
  inscription("text/plain;charset=utf-8", name).to_witness()
}

/// Inscribes `name` spending output 0 of transaction `tx` in block `block`, then mines a block.
fn register(context: &Context, block: usize, tx: usize, name: &str) -> InscriptionId {
  let txid = context.core.broadcast_tx(TransactionTemplate {
    inputs: &[(block, tx, 0, name_witness(name))],
    ..default()
  });
  context.mine_blocks(1);
  InscriptionId { txid, index: 0 }
}

fn winner(context: &Context, name: &str) -> Option<InscriptionId> {
  context
    .index
    .ni_name(name)
    .unwrap()
    .map(|info| info.registration.brief.id)
}

#[test]
fn a_names_first_inscription_wins_for_good() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(2);
  let id = register(&context, 1, 0, "alice.ltc");
  assert_eq!(winner(&context, " Alice.LTC "), Some(id));
  let info = context.index.ni_name("alice.ltc").unwrap().unwrap();
  assert_eq!(info.registration.brief.height, 3);
  assert_eq!(info.set.map(|set| set.site), None);
  register(&context, 2, 0, "Alice.LTC\n");
  assert_eq!(winner(&context, "alice.ltc"), Some(id));
  assert_eq!(context.index.ni_status().unwrap().unwrap().names, 1);
  assert_eq!(
    context.index.ni_newest_names(5).unwrap()[0].name,
    "alice.ltc"
  );
}

#[test]
fn a_name_in_the_block_of_its_commit_counts() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(1);
  let commit = context.core.broadcast_tx(TransactionTemplate {
    inputs: &[(1, 0, 0, Witness::new())],
    ..default()
  });
  context.core.state().mempool.push(Transaction {
    version: Version(2),
    lock_time: LockTime::ZERO,
    input: vec![TxIn {
      previous_output: OutPoint::new(commit, 0),
      script_sig: ScriptBuf::new(),
      sequence: Sequence::MAX,
      witness: name_witness("alice.ltc"),
    }],
    output: vec![TxOut {
      value: Amount::from_sat(10_000),
      script_pubkey: ScriptBuf::new(),
    }],
  });
  context.mine_blocks(1);
  assert_eq!(
    winner(&context, "alice.ltc"),
    Some(InscriptionId {
      txid: context.core.tx(2, 2).compute_txid(),
      index: 0,
    })
  );
}

/// One input's witness with an envelope for each name, in order.
fn names_witness(names: &[&str]) -> Witness {
  let inscriptions = names
    .iter()
    .map(|name| inscription("text/plain;charset=utf-8", name))
    .collect::<Vec<Inscription>>();
  let script =
    Inscription::append_batch_reveal_script_to_builder(&inscriptions, ScriptBuf::builder())
      .into_script();
  let mut witness = Witness::new();
  witness.push(script);
  witness.push([]);
  witness
}

#[test]
fn in_one_block_ords_order_decides() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(2);
  let first = context.core.broadcast_tx(TransactionTemplate {
    inputs: &[(1, 0, 0, name_witness("tie.ltc"))],
    ..default()
  });
  context.core.broadcast_tx(TransactionTemplate {
    inputs: &[(2, 0, 0, name_witness("tie.ltc"))],
    ..default()
  });
  context.mine_blocks(1);
  assert_eq!(
    winner(&context, "tie.ltc"),
    Some(InscriptionId {
      txid: first,
      index: 0
    })
  );

  // several envelopes in one input: each name counts, and the first of a name wins
  let txid = context.core.broadcast_tx(TransactionTemplate {
    inputs: &[(3, 0, 0, names_witness(&["one.ltc", "dup.ltc", "dup.ltc"]))],
    ..default()
  });
  context.mine_blocks(1);
  assert_eq!(
    winner(&context, "one.ltc"),
    Some(InscriptionId { txid, index: 0 })
  );
  assert_eq!(
    winner(&context, "dup.ltc"),
    Some(InscriptionId { txid, index: 1 })
  );
}

#[test]
fn only_a_plain_text_name_is_a_registration() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(5);
  for (block, inscription) in [
    (
      1,
      inscription(
        "application/json",
        r#"{"p":"ni","op":"name","name":"json.ltc"}"#,
      ),
    ),
    (2, inscription("text/html", "html.ltc")),
    (3, inscription("text/plain", "icann.com")),
    (4, inscription("text/plain", "two.ltc three.ltc")),
    (
      5,
      Inscription {
        content_type: Some("text/plain".into()),
        body: Some("deleg.ltc".into()),
        delegate: Some(
          InscriptionId {
            txid: Txid::all_zeros(),
            index: 0,
          }
          .value(),
        ),
        ..default()
      },
    ),
  ] {
    context.core.broadcast_tx(TransactionTemplate {
      inputs: &[(block, 0, 0, inscription.to_witness())],
      ..default()
    });
  }
  context.mine_blocks(1);
  for name in ["json.ltc", "html.ltc", "icann.com", "two.ltc", "deleg.ltc"] {
    assert_eq!(winner(&context, name), None, "{name}");
  }
  assert_eq!(context.index.ni_status().unwrap().unwrap().names, 0);
}

#[test]
fn without_the_flag_there_is_no_ni() {
  let context = Context::builder().build();
  context.mine_blocks(1);
  register(&context, 1, 0, "alice.ltc");
  assert!(context.index.ni().is_none());
  assert!(context.index.ni_status().unwrap().is_none());
  assert!(context.index.ni_name("alice.ltc").unwrap().is_none());
  assert!(stored(&context.index.database).unwrap().is_none());
}

#[test]
fn an_index_built_without_ni_opens_without_the_flag_and_is_refused_with_it() {
  let context = Context::builder().build();
  context.mine_blocks(2);
  let context = reopen(context);
  assert!(context.index.ni().is_none());
  let Context { index, tempdir, .. } = context;
  drop(index);
  let err = Context::builder()
    .arg("--index-ni")
    .tempdir(tempdir)
    .try_build()
    .err()
    .unwrap();
  assert!(
    err.to_string().contains("built without --index-ni"),
    "{err}"
  );
}

#[test]
fn an_index_built_with_ni_keeps_it_without_the_flag() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(1);
  let alice = register(&context, 1, 0, "alice.ltc");
  let context = reopen(context);
  context.mine_blocks(1);
  assert_eq!(winner(&context, "alice.ltc"), Some(alice));
  assert_eq!(context.index.ni_status().unwrap().unwrap().names, 1);
}

#[test]
fn an_index_from_another_version_of_ni_is_refused() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(2);
  let Context { index, tempdir, .. } = context;
  // what the NI of JSON names left: no version
  let wtx = index.database.begin_write().unwrap();
  wtx
    .open_table(NI_SETTINGS)
    .unwrap()
    .remove(VERSION)
    .unwrap();
  wtx.commit().unwrap();
  drop(index);
  let err = Context::builder()
    .arg("--index-ni")
    .tempdir(tempdir)
    .try_build()
    .err()
    .unwrap();
  assert!(err.to_string().contains("another version of NI"), "{err}");
}

#[test]
fn an_index_updated_without_ni_is_refused() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(2);
  let Context { index, tempdir, .. } = context;
  // what an ord without NI leaves behind: blocks that NI never saw
  let wtx = index.database.begin_write().unwrap();
  wtx
    .open_table(NI_SETTINGS)
    .unwrap()
    .insert(NEXT, 2)
    .unwrap();
  wtx.commit().unwrap();
  drop(index);
  let err = Context::builder()
    .arg("--index-ni")
    .tempdir(tempdir)
    .try_build()
    .err()
    .unwrap();
  assert!(
    err
      .to_string()
      .contains("updated without NI from block 2 to 3"),
    "{err}"
  );
}

#[test]
fn a_reorg_rolls_registrations_back() {
  let mut context = Context::builder().arg("--index-ni").build();
  context.index.set_durability(redb::Durability::Immediate);
  context.mine_blocks(2);
  let first = register(&context, 1, 0, "reorg.ltc");
  // block 4, replaced by one without it (ord sees the reorg at the next block): its name is nobody's
  register(&context, 2, 0, "gone.ltc");
  context.core.invalidate_tip();
  context.mine_blocks(2);
  assert_eq!(winner(&context, "gone.ltc"), None);
  assert_eq!(winner(&context, "reorg.ltc"), Some(first));
  assert_eq!(context.index.ni_status().unwrap().unwrap().names, 1);
}

fn op_inscription(body: &str, parents: &[InscriptionId]) -> Inscription {
  Inscription {
    content_type: Some("application/json".into()),
    body: Some(body.as_bytes().into()),
    parents: parents.iter().map(|parent| parent.value()).collect(),
    ..default()
  }
}

/// Reveals an inscription in the next block, funded by the tip's coinbase and spending `spend` (its parents' outputs)
/// into the block's one transaction: the inscription and everything spent end up at (height, 1, 0).
fn reveal(
  context: &Context,
  spend: &[(usize, usize, usize)],
  inscription: Inscription,
) -> (InscriptionId, (usize, usize, usize)) {
  let tip = usize::try_from(context.index.block_count().unwrap()).unwrap() - 1;
  let mut inputs = spend
    .iter()
    .map(|&(block, tx, vout)| (block, tx, vout, Witness::new()))
    .collect::<Vec<(usize, usize, usize, Witness)>>();
  inputs.push((tip, 0, 0, inscription.to_witness()));
  let txid = context.core.broadcast_tx(TransactionTemplate {
    inputs: &inputs,
    ..default()
  });
  context.mine_blocks(1);
  (InscriptionId { txid, index: 0 }, (tip + 1, 1, 0))
}

/// A site with two versions, its name, a ring both ways, three signs (one proving a name, one claiming a name it
/// doesn't hold) and its owner's rules, one per block:
///
///   2 alice.ltc   3 bob.ltc   4 the root   5 version 1   6 alice.ltc → the root   7 a ring of alice.ltc and bob.ltc
///   8 version 2, in the ring   9 bob.ltc signs   10 an anonymous sign   11 a sign claiming alice.ltc
///   12 the rules: the anonymous sign hidden   13 the ring now only alice.ltc
struct Browse {
  context: Context,
  bob: InscriptionId,
  site: InscriptionId,
  versions: [InscriptionId; 2],
  ring: InscriptionId,
  update: InscriptionId,
  signs: [InscriptionId; 3],
  rules: InscriptionId,
}

fn browse() -> Browse {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(1);
  let alice = register(&context, 1, 0, "alice.ltc");
  let bob = register(&context, 2, 0, "bob.ltc");
  let (site, at) = reveal(
    &context,
    &[],
    inscription(
      "text/html;charset=utf-8",
      "<!doctype html><title>Alice&apos;s  Aquarium</title><h1>Fish!</h1>",
    ),
  );
  let commit = |message: &str, rings: &str| {
    format!(
      r#"{{"p":"ni","op":"commit","tree":{{"index.html":"{site}"}},"message":"{message}"{rings}}}"#
    )
  };
  let (v1, at) = reveal(
    &context,
    &[at],
    op_inscription(&commit("first", ""), &[site]),
  );
  reveal(
    &context,
    &[(2, 1, 0)],
    op_inscription(
      &format!(r#"{{"p":"ni","op":"set","site":"{site}"}}"#),
      &[alice],
    ),
  );
  let (ring, ring_at) = reveal(
    &context,
    &[],
    op_inscription(
      r#"{"p":"ni","op":"ring","title":"Fish Tanks","members":["alice.ltc","bob.ltc"]}"#,
      &[],
    ),
  );
  let (v2, at) = reveal(
    &context,
    &[at],
    op_inscription(
      &commit("second", &format!(r#","rings":["{ring}"]"#)),
      &[site],
    ),
  );
  let sign = |name: &str, message: &str| {
    format!(r#"{{"p":"ni","op":"sign","site":"{site}"{name},"message":"{message}"}}"#)
  };
  let (named, _) = reveal(
    &context,
    &[(3, 1, 0)],
    op_inscription(&sign(r#","name":"bob.ltc""#, "Hi Alice!"), &[bob]),
  );
  let (anonymous, _) = reveal(&context, &[], op_inscription(&sign("", "Nice fish"), &[]));
  let (fake, _) = reveal(
    &context,
    &[],
    op_inscription(&sign(r#","name":"alice.ltc""#, "I am Alice"), &[]),
  );
  let (rules, _) = reveal(
    &context,
    &[at],
    op_inscription(
      &format!(r#"{{"p":"ni","op":"guestbook","hide":["{anonymous}"]}}"#),
      &[site],
    ),
  );
  let (update, _) = reveal(
    &context,
    &[ring_at],
    op_inscription(
      r#"{"p":"ni","op":"ring","title":"Fish Tanks 2","members":["alice.ltc"]}"#,
      &[ring],
    ),
  );
  Browse {
    context,
    bob,
    site,
    versions: [v1, v2],
    ring,
    update,
    signs: [named, anonymous, fake],
    rules,
  }
}

#[test]
fn status_counts_sites_rings_and_signs() {
  let browse = browse();
  let status = browse.context.index.ni_status().unwrap().unwrap();
  assert_eq!(
    (
      status.names,
      status.sites,
      status.rings,
      status.signs,
      status.ops
    ),
    (2, 1, 1, 3, 11)
  );
}

#[test]
fn a_guestbook_as_its_rules_leave_it() {
  let browse = browse();
  let index = &browse.context.index;
  let [named, anonymous, fake] = browse.signs;
  let book = index
    .ni_guestbook("Alice.ltc", 100, None)
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!(book.site, browse.site);
  assert_eq!(book.name.as_deref(), Some("alice.ltc"));
  assert_eq!(book.rules.id, Some(browse.rules));
  assert_eq!(book.rules.signers, "anyone");
  assert_eq!(book.rules.hide, vec![anonymous.to_string()]);
  // newest first; a name counts only from a child of its winning registration
  assert_eq!(
    book
      .entries
      .iter()
      .map(|entry| (
        entry.id,
        entry.name.clone(),
        entry.message.as_str(),
        entry.height
      ))
      .collect::<Vec<_>>(),
    vec![
      (fake, None, "I am Alice", 11),
      (named, Some("bob.ltc".into()), "Hi Alice!", 9),
    ]
  );
  assert_eq!((book.count, book.hidden, book.more), (2, 1, false));
  assert!(book.entries[0].time > 0);

  // by root, a page at a time
  let page = index
    .ni_guestbook(&browse.site.to_string(), 1, None)
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!(page.name, None);
  assert_eq!((page.entries[0].id, page.more), (fake, true));
  let next = index
    .ni_guestbook(&browse.site.to_string(), 1, Some(&fake.to_string()))
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!((next.entries[0].id, next.more), (named, false));
  assert_eq!(
    index
      .ni_guestbook("alice.ltc", 1, Some(&browse.bob.to_string()))
      .unwrap()
      .unwrap()
      .err(),
    Some(BadCursor)
  );
  // no site: a name pointing nowhere, an id that isn't an inscription
  assert!(index.ni_guestbook("bob.ltc", 10, None).unwrap().is_none());
  assert!(
    index
      .ni_guestbook(&inscription_id(1).to_string(), 10, None)
      .unwrap()
      .is_none()
  );
  // the bob.ltc registration has no signs of its own
  let empty = index
    .ni_guestbook(&browse.bob.to_string(), 10, None)
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!((empty.entries.len(), empty.count), (0, 0));
}

#[test]
fn the_feed_newest_first() {
  let browse = browse();
  let index = &browse.context.index;
  let feed = index.ni_feed(None, 100).unwrap().unwrap().unwrap();
  let items = serde_json::to_value(&feed.items).unwrap();
  assert_eq!(
    items
      .as_array()
      .unwrap()
      .iter()
      .map(|item| (
        item["kind"].as_str().unwrap(),
        item["id"].as_str().unwrap().to_owned()
      ))
      .collect::<Vec<_>>(),
    vec![
      ("ring", browse.update.to_string()),
      ("version", browse.versions[1].to_string()),
      ("ring", browse.ring.to_string()),
      ("site", browse.versions[0].to_string()),
    ]
  );
  assert_eq!(items[0]["ring"], browse.ring.to_string());
  assert_eq!(items[0]["update"], true);
  assert_eq!(items[0]["title"], "Fish Tanks 2");
  assert_eq!(items[0]["members"], 1);
  assert_eq!(items[1]["site"], browse.site.to_string());
  assert_eq!(items[1]["version"], 2);
  assert_eq!(items[1]["message"], "second");
  assert_eq!(items[1]["names"], serde_json::json!(["alice.ltc"]));
  assert_eq!(items[1]["title"], "Alice's Aquarium");
  assert_eq!(items[1]["height"], 8);
  assert!(!feed.more);

  let page = index.ni_feed(None, 2).unwrap().unwrap().unwrap();
  assert_eq!((page.items.len(), page.more), (2, true));
  let older = index
    .ni_feed(Some(&browse.versions[1].to_string()), 2)
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!((older.items.len(), older.more), (2, false));
  let below = index.ni_feed(Some("7"), 100).unwrap().unwrap().unwrap();
  assert_eq!(below.items.len(), 1);
  assert_eq!(
    index.ni_feed(Some("x"), 1).unwrap().unwrap().err(),
    Some(BadCursor)
  );
  // an inscription that isn't an op isn't an item
  assert_eq!(
    index
      .ni_feed(Some(&browse.site.to_string()), 1)
      .unwrap()
      .unwrap()
      .err(),
    Some(BadCursor)
  );
}

#[test]
fn rings_and_a_sites_neighbors() {
  let browse = browse();
  let index = &browse.context.index;
  let rings = index.ni_rings(None, 100).unwrap().unwrap().unwrap();
  assert_eq!((rings.rings.len(), rings.more), (1, false));
  let rings = rings.rings;
  assert_eq!(rings[0].brief.id, browse.ring);
  assert_eq!(
    (rings[0].title.as_str(), rings[0].members, rings[0].updated),
    ("Fish Tanks 2", 1, 13)
  );

  let site = index
    .ni_site_rings(&browse.site.to_string())
    .unwrap()
    .unwrap();
  assert_eq!(site.rings.len(), 1);
  let ring = &site.rings[0];
  assert_eq!((ring.id, ring.members, ring.member), (browse.ring, 1, true));
  assert_eq!(ring.number, rings[0].brief.number);
  assert_eq!(ring.prev.as_deref(), Some("alice.ltc"));
  assert_eq!(ring.next.as_deref(), Some("alice.ltc"));
  assert!(
    index
      .ni_site_rings(&browse.bob.to_string())
      .unwrap()
      .is_none()
  );

  let (_, live) = index
    .ni_ring_live(&browse.ring.to_string())
    .unwrap()
    .unwrap();
  assert_eq!(live.len(), 1);
  assert_eq!(index.ni_ring_position(&live, "ALICE.ltc").unwrap(), Some(0));
  assert_eq!(
    index
      .ni_ring_position(&live, &browse.site.to_string())
      .unwrap(),
    Some(0)
  );
  assert_eq!(index.ni_ring_position(&live, "bob.ltc").unwrap(), None);
}

#[test]
fn random_sites_and_search() {
  let browse = browse();
  let index = &browse.context.index;
  let random = index.ni_random(&[]).unwrap().unwrap();
  assert_eq!(
    (
      random.site,
      random.name.as_str(),
      random.version,
      random.height
    ),
    (browse.site, "alice.ltc", 2, 8)
  );
  assert!(index.ni_random(&["alice.ltc"]).unwrap().is_none());
  assert!(
    index
      .ni_random(&[&browse.site.to_string()])
      .unwrap()
      .is_none()
  );

  let search = |q: &str| serde_json::to_value(index.ni_search(q, 20).unwrap().unwrap()).unwrap();
  let ali = search("ali");
  assert_eq!(
    ali["names"],
    serde_json::json!([{ "name": "alice.ltc", "site": browse.site }])
  );
  assert_eq!(ali["sites"][0]["title"], "Alice's Aquarium");
  assert_eq!(ali["sites"][0]["names"], serde_json::json!(["alice.ltc"]));
  assert_eq!(
    search("ob")["names"],
    serde_json::json!([{ "name": "bob.ltc", "site": null }])
  );
  assert_eq!(search("aqua")["names"], serde_json::json!([]));
  assert_eq!(search("fish")["rings"][0]["id"], browse.ring.to_string());
  assert_eq!(search("tank")["rings"][0]["title"], "Fish Tanks 2");
}

#[test]
fn what_a_missing_page_is() {
  let browse = browse();
  let index = &browse.context.index;
  assert_eq!(
    index.ni_missing("carol.ltc", Pin::Head).unwrap(),
    Missing::Free("carol.ltc".into())
  );
  assert!(matches!(
    index.ni_missing("bob.ltc", Pin::Head).unwrap(),
    Missing::NoSite { name, height: 3, .. } if name == "bob.ltc"
  ));
  assert_eq!(
    index.ni_missing("alice.ltc", Pin::Version(9)).unwrap(),
    Missing::NoVersion
  );
  assert_eq!(
    index.ni_missing("alice.ltc", Pin::Head).unwrap(),
    Missing::NoFile
  );
  assert_eq!(
    index.ni_missing("nonsense", Pin::Head).unwrap(),
    Missing::NotAName
  );
  assert_eq!(
    index
      .ni_missing(&inscription_id(1).to_string(), Pin::Head)
      .unwrap(),
    Missing::Unknown
  );
  // a name claimed a block ago is its holder's at once
  register(&browse.context, 13, 0, "dave.ltc");
  assert!(matches!(
    index.ni_missing("dave.ltc", Pin::Head).unwrap(),
    Missing::NoSite { name, height: 14, .. } if name == "dave.ltc"
  ));
}

#[test]
fn a_reorg_takes_its_signs_along() {
  let mut context = Context::builder().arg("--index-ni").build();
  context.index.set_durability(redb::Durability::Immediate);
  context.mine_blocks(1);
  let (site, _) = reveal(&context, &[], inscription("text/html", "<h1>site</h1>"));
  let sign = |message: &str| {
    op_inscription(
      &format!(r#"{{"p":"ni","op":"sign","site":"{site}","message":"{message}"}}"#),
      &[],
    )
  };
  let (kept, _) = reveal(&context, &[], sign("kept"));
  let (gone, _) = reveal(&context, &[], sign("gone soon"));
  let entries = |context: &Context| {
    context
      .index
      .ni_guestbook(&site.to_string(), 100, None)
      .unwrap()
      .unwrap()
      .unwrap()
      .entries
      .iter()
      .map(|entry| entry.id)
      .collect::<Vec<InscriptionId>>()
  };
  assert_eq!(entries(&context), vec![gone, kept]);
  // the block with the second sign is replaced by one without it (ord sees the reorg at the next block)
  context.core.invalidate_tip();
  context.mine_blocks(2);
  assert_eq!(entries(&context), vec![kept]);
  assert_eq!(context.index.ni_status().unwrap().unwrap().signs, 1);
}

/// The same index opened again on the same chain, as a restarted ord would.
fn reopen(context: Context) -> Context {
  let Context {
    index,
    core,
    tempdir,
  } = context;
  drop(index);
  let options = Options::try_parse_from([
    "ord".into(),
    "--bitcoin-rpc-url".into(),
    core.url(),
    "--datadir".into(),
    tempdir.path().display().to_string(),
    "--cookie-file".into(),
    tempdir.path().join("cookie").display().to_string(),
    "--chain=regtest".into(),
  ])
  .unwrap();
  let index = Index::open(&Settings::from_options(options).or_defaults().unwrap()).unwrap();
  index.update().unwrap();
  Context {
    index,
    core,
    tempdir,
  }
}

fn entries(index: &Index, site: &str) -> Vec<(InscriptionId, Option<String>)> {
  index
    .ni_guestbook(site, 100, None)
    .unwrap()
    .unwrap()
    .unwrap()
    .entries
    .into_iter()
    .map(|entry| (entry.id, entry.name))
    .collect()
}

/// Every rule the owner has, as ni-indexer's test has them: names only, a name hidden, a sign from a registration
/// that lost, rules from someone who doesn't hold the root, the defaults put back, and a closed guestbook.
#[test]
fn a_guestbooks_rules_names_only_closed_and_only_the_roots_own() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(2);
  // 3 alice.ltc   4 alice.ltc again, committed later, so it lost   5 bob.ltc
  let alice = register(&context, 1, 0, "alice.ltc");
  let late = register(&context, 2, 0, "alice.ltc");
  let bob = register(&context, 3, 0, "bob.ltc");
  let (site, _) = reveal(
    &context,
    &[],
    inscription("text/html;charset=utf-8", "<title>Rules</title>"),
  );
  reveal(
    &context,
    &[(6, 1, 0)],
    op_inscription(
      &format!(r#"{{"p":"ni","op":"commit","tree":{{"index.html":"{site}"}}}}"#),
      &[site],
    ),
  );
  reveal(
    &context,
    &[(3, 1, 0)],
    op_inscription(
      &format!(r#"{{"p":"ni","op":"set","site":"{site}"}}"#),
      &[alice],
    ),
  );
  let sign = |name: &str, message: &str| {
    format!(r#"{{"p":"ni","op":"sign","site":"{site}"{name},"message":"{message}"}}"#)
  };
  let (lost, _) = reveal(
    &context,
    &[(4, 1, 0)],
    op_inscription(
      &sign(r#","name":"alice.ltc""#, "from the registration that lost"),
      &[late],
    ),
  );
  let (proved, _) = reveal(
    &context,
    &[(5, 1, 0)],
    op_inscription(&sign(r#","name":"bob.ltc""#, "bob, proved"), &[bob]),
  );
  let (anonymous, _) = reveal(
    &context,
    &[],
    op_inscription(&sign("", "nobody in particular"), &[]),
  );
  let (second, _) = reveal(
    &context,
    &[(9, 1, 0), (10, 1, 0)],
    op_inscription(
      &sign(r#","name":"bob.ltc""#, "bob, from his second parent"),
      &[late, bob],
    ),
  );
  reveal(
    &context,
    &[],
    op_inscription(r#"{"p":"ni","op":"guestbook","signers":"nobody"}"#, &[]),
  );
  let (rules, _) = reveal(
    &context,
    &[(7, 1, 0)],
    op_inscription(
      r#"{"p":"ni","op":"guestbook","hide":["bob.ltc"],"signers":"names"}"#,
      &[site],
    ),
  );
  let index = &context.index;
  let book = index
    .ni_guestbook("alice.ltc", 100, None)
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!(
    (book.rules.id, book.rules.signers, book.rules.hide.clone()),
    (Some(rules), "names", vec!["bob.ltc".to_string()])
  );
  assert_eq!((book.entries.len(), book.count, book.hidden), (0, 0, 4));

  reveal(
    &context,
    &[(14, 1, 0)],
    op_inscription(r#"{"p":"ni","op":"guestbook"}"#, &[site]),
  );
  let book = index
    .ni_guestbook("alice.ltc", 100, None)
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!(book.rules.signers, "anyone");
  assert_eq!((book.count, book.hidden), (4, 0));
  assert_eq!(
    entries(index, "alice.ltc"),
    vec![
      (second, Some("bob.ltc".into())),
      (anonymous, None),
      (proved, Some("bob.ltc".into())),
      (lost, None),
    ]
  );

  reveal(
    &context,
    &[(15, 1, 0)],
    op_inscription(r#"{"p":"ni","op":"guestbook","signers":"nobody"}"#, &[site]),
  );
  let book = index
    .ni_guestbook(&site.to_string(), 100, None)
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!(
    (
      book.rules.signers,
      book.entries.len(),
      book.count,
      book.hidden
    ),
    ("nobody", 0, 0, 4)
  );
}

#[test]
fn the_feed_reaches_past_100_000_other_ops() {
  let context = Context::builder().arg("--index-ni").build();
  // the coinbases of blocks 1 to 26 pay for the signs
  context.mine_blocks(27);
  let (site, at) = reveal(
    &context,
    &[],
    inscription("text/html", "<title>Old</title>"),
  );
  let (version, _) = reveal(
    &context,
    &[at],
    op_inscription(
      &format!(r#"{{"p":"ni","op":"commit","tree":{{"index.html":"{site}"}}}}"#),
      &[site],
    ),
  );
  // blocks 30 to 55: 100,001 guestbook entries, every one newer than the feed's only item, 4,000 a block
  let body = format!(r#"{{"p":"ni","op":"sign","site":"{site}","message":"hi"}}"#);
  let mut last = None;
  for block in 1..=26 {
    let signs = (0..if block < 26 { 4000 } else { 1 })
      .map(|_| inscription("application/json", body.as_str()))
      .collect::<Vec<Inscription>>();
    let mut witness = Witness::new();
    witness.push(
      Inscription::append_batch_reveal_script_to_builder(&signs, ScriptBuf::builder())
        .into_script(),
    );
    witness.push([]);
    let txid = context.core.broadcast_tx(TransactionTemplate {
      inputs: &[(block, 0, 0, witness)],
      ..default()
    });
    context.mine_blocks(1);
    last = Some(InscriptionId { txid, index: 0 });
  }
  let index = &context.index;
  assert_eq!(index.ni_status().unwrap().unwrap().ops, 100_002);
  let ids = |feed: Feed| {
    serde_json::to_value(&feed.items)
      .unwrap()
      .as_array()
      .unwrap()
      .iter()
      .map(|item| item["id"].as_str().unwrap().to_owned())
      .collect::<Vec<String>>()
  };
  let feed = index.ni_feed(None, 10).unwrap().unwrap().unwrap();
  assert!(!feed.more);
  assert_eq!(ids(feed), vec![version.to_string()]);
  // by height and by an op's id, as ni-core pages it
  let last = last.unwrap().to_string();
  for before in ["56", "30", last.as_str()] {
    let page = index.ni_feed(Some(before), 10).unwrap().unwrap().unwrap();
    assert_eq!(ids(page), vec![version.to_string()], "{before}");
  }
  assert!(ids(index.ni_feed(Some("29"), 10).unwrap().unwrap().unwrap()).is_empty());
  let book = index
    .ni_guestbook(&site.to_string(), 2, None)
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!(
    (book.count, book.entries.len(), book.more),
    (100_001, 2, true)
  );
}

#[test]
fn a_name_with_many_signs_resolves_by_its_newest_set() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(1);
  // 2 alice.ltc   3 a site   4 its version   5 alice.ltc → the site   6 2,000 signs as alice.ltc
  // 7 another site   8 alice.ltc → it
  let alice = register(&context, 1, 0, "alice.ltc");
  let (site, at) = reveal(
    &context,
    &[],
    inscription("text/html", "<title>One</title>"),
  );
  reveal(
    &context,
    &[at],
    op_inscription(
      &format!(r#"{{"p":"ni","op":"commit","tree":{{"index.html":"{site}"}}}}"#),
      &[site],
    ),
  );
  let set = |site: InscriptionId| {
    op_inscription(
      &format!(r#"{{"p":"ni","op":"set","site":"{site}"}}"#),
      &[alice],
    )
  };
  reveal(&context, &[(2, 1, 0)], set(site));
  let body =
    format!(r#"{{"p":"ni","op":"sign","site":"{site}","name":"alice.ltc","message":"me again"}}"#);
  let signs = (0..2000)
    .map(|_| op_inscription(&body, &[alice]))
    .collect::<Vec<Inscription>>();
  let mut witness = Witness::new();
  witness.push(
    Inscription::append_batch_reveal_script_to_builder(&signs, ScriptBuf::builder()).into_script(),
  );
  witness.push([]);
  context.core.broadcast_tx(TransactionTemplate {
    inputs: &[(5, 1, 0, Witness::new()), (5, 0, 0, witness)],
    ..default()
  });
  context.mine_blocks(1);
  let index = &context.index;
  let book = index
    .ni_guestbook("alice.ltc", 1, None)
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!(
    (book.count, book.entries[0].name.as_deref()),
    (2000, Some("alice.ltc"))
  );

  let (other, _) = reveal(
    &context,
    &[],
    inscription("text/html", "<title>Two</title>"),
  );
  reveal(&context, &[(6, 1, 0)], set(other));
  let info = index.ni_name("alice.ltc").unwrap().unwrap();
  assert_eq!(
    info.set.as_ref().map(|set| set.site.clone()),
    Some(other.to_string())
  );
  assert_eq!(index.ni_site_of("alice.ltc").unwrap().unwrap().0, other);
  assert_eq!(
    index.ni_name_sites().unwrap().by_site.get(&other),
    Some(&vec!["alice.ltc".to_string()])
  );
  let history = index.ni_name_history(&info).unwrap();
  assert_eq!(
    history
      .iter()
      .map(|set| set.site.clone())
      .collect::<Vec<String>>(),
    vec![other.to_string(), site.to_string()]
  );
}

#[test]
fn a_rings_sites_its_join_requests_and_its_number() {
  let browse = browse();
  let context = &browse.context;
  let index = &context.index;
  // 14 another site   15 its first version lists the ring, which doesn't list it: a request to join
  let (other, at) = reveal(
    context,
    &[],
    inscription("text/html", "<title>Second</title>"),
  );
  let commit = |rings: &str| {
    op_inscription(
      &format!(r#"{{"p":"ni","op":"commit","tree":{{"index.html":"{other}"}}{rings}}}"#),
      &[other],
    )
  };
  let listing = format!(r#","rings":["{}"]"#, browse.ring);
  let (_, at) = reveal(context, &[at], commit(&listing));
  let ring = index.ni_ring(&browse.ring.to_string()).unwrap().unwrap();
  let json = serde_json::to_value(&ring).unwrap();
  assert_eq!(json["title"], "Fish Tanks 2");
  assert_eq!(json["updated"], 13);
  assert_eq!(json["update"]["id"], browse.update.to_string());
  assert_eq!(
    json["members"],
    serde_json::json!([{ "site": browse.site, "name": "alice.ltc", "title": "Alice's Aquarium" }])
  );
  assert_eq!(
    json["asking"],
    serde_json::json!([{ "site": other, "name": null, "title": "Second", "since": 15 }])
  );
  assert_eq!(
    json["sites"],
    serde_json::json!([{ "member": "alice.ltc", "site": browse.site, "listed": true }])
  );
  // the ring by its number, wherever an id goes
  let number = ring.brief.number.to_string();
  assert_eq!(
    index.ni_ring(&number).unwrap().unwrap().brief.id,
    browse.ring
  );
  assert_eq!(index.ni_ring_live(&number).unwrap().unwrap().1.len(), 1);
  assert!(index.ni_ring(&browse.update.to_string()).unwrap().is_none());
  let older = index.ni_rings(Some(&number), 10).unwrap().unwrap().unwrap();
  assert_eq!((older.rings.len(), older.more), (0, false));
  let first = index.ni_rings(None, 1).unwrap().unwrap().unwrap();
  assert_eq!((first.rings.len(), first.more), (1, false));
  for bad in ["x", "-0x1", &browse.site.to_string()] {
    assert_eq!(
      index.ni_rings(Some(bad), 10).unwrap().unwrap().err(),
      Some(BadCursor),
      "{bad}"
    );
  }

  // 16 its next version still lists the ring: asking since 15   17 one that doesn't: asking no more
  let (_, at) = reveal(context, &[at], commit(&listing));
  let ring = index.ni_ring(&number).unwrap().unwrap();
  assert_eq!(
    ring
      .asking
      .iter()
      .map(|asking| asking.since)
      .collect::<Vec<u32>>(),
    vec![15]
  );
  reveal(context, &[at], commit(""));
  assert!(index.ni_ring(&number).unwrap().unwrap().asking.is_empty());
}

#[test]
fn search_reads_descriptions_and_keywords() {
  let browse = browse();
  let context = &browse.context;
  let index = &context.index;
  let (recipes, at) = reveal(
    context,
    &[],
    inscription(
      "text/html;charset=utf-8",
      "<title>Ruth</title><meta name=\"description\" content=\"Home cooking &amp; pies\">\
       <meta name=keywords content='recipes, baking'>",
    ),
  );
  reveal(
    context,
    &[at],
    op_inscription(
      &format!(r#"{{"p":"ni","op":"commit","tree":{{"index.html":"{recipes}"}}}}"#),
      &[recipes],
    ),
  );
  let search = |q: &str| serde_json::to_value(index.ni_search(q, 20).unwrap().unwrap()).unwrap();
  assert_eq!(
    search("cooking")["sites"],
    serde_json::json!([{ "site": recipes, "names": [], "title": "Ruth", "description": "Home cooking & pies",
      "version": 1, "match": "description" }])
  );
  assert_eq!(search("bak")["sites"][0]["match"], "keywords");
  assert_eq!(search("aquarium")["sites"][0]["match"], "title");
  assert_eq!(
    search("tanks")["rings"][0]["number"],
    serde_json::to_value(
      index
        .ni_ring(&browse.ring.to_string())
        .unwrap()
        .unwrap()
        .brief
        .number
    )
    .unwrap()
  );
  // a site's answer names the names pointing at it
  assert_eq!(
    index
      .ni_site(&browse.site.to_string(), Pin::Head)
      .unwrap()
      .unwrap()
      .names,
    vec!["alice.ltc".to_string()]
  );
  assert!(
    index
      .ni_site(&recipes.to_string(), Pin::Head)
      .unwrap()
      .unwrap()
      .names
      .is_empty()
  );
}

#[test]
fn what_a_roots_metadata_says_comes_before_its_page() {
  let browse = browse();
  let context = &browse.context;
  let index = &context.index;
  let mut metadata = Vec::new();
  ciborium::into_writer(
    &serde_json::json!({ "title": "Ruth's  Kitchen &amp; more", "subject": "baking, family", "type": "app",
      "creator": "Ruth", "language": 7 }),
    &mut metadata,
  )
  .unwrap();
  let (recipes, at) = reveal(
    context,
    &[],
    Inscription {
      metadata: Some(metadata),
      ..inscription(
        "text/html;charset=utf-8",
        "<title>Old</title><meta name=\"description\" content=\"Home cooking\">\
         <meta name=keywords content='recipes'>",
      )
    },
  );
  // a root says nothing of a site until it has a version
  let search = |q: &str| serde_json::to_value(index.ni_search(q, 20).unwrap().unwrap()).unwrap();
  assert_eq!(search("kitchen")["sites"], serde_json::json!([]));
  let (v1, _) = reveal(
    context,
    &[at],
    op_inscription(
      &format!(r#"{{"p":"ni","op":"commit","tree":{{"index.html":"{recipes}"}}}}"#),
      &[recipes],
    ),
  );
  // the root's title and subject, as written, and the page's description, which the root doesn't give
  assert_eq!(
    search("kitchen")["sites"],
    serde_json::json!([{ "site": recipes, "names": [], "title": "Ruth's Kitchen &amp; more",
      "description": "Home cooking", "version": 1, "type": "app", "match": "title" }])
  );
  assert_eq!(search("cooking")["sites"][0]["match"], "description");
  assert_eq!(search("family")["sites"][0]["match"], "keywords");
  // what the root says stands in for the page's
  assert_eq!(search("old")["sites"], serde_json::json!([]));
  assert_eq!(search("recipes")["sites"], serde_json::json!([]));
  // the feed shows the same title
  let feed = serde_json::to_value(index.ni_feed(None, 1).unwrap().unwrap().unwrap()).unwrap();
  assert_eq!(feed["items"][0]["id"], v1.to_string());
  assert_eq!(feed["items"][0]["title"], "Ruth's Kitchen &amp; more");
  // a site whose root says nothing is found by its page, as before
  assert_eq!(search("aquarium")["sites"][0]["match"], "title");
  assert!(search("aquarium")["sites"][0].get("type").is_none());
}

#[test]
fn dublin_core_is_text_under_its_keys() {
  let about = |json: serde_json::Value| {
    let mut cbor = Vec::new();
    ciborium::into_writer(&json, &mut cbor).unwrap();
    dublin_core(Some(&ciborium::from_reader::<Value, _>(&cbor[..]).unwrap()))
  };
  assert_eq!(
    about(
      serde_json::json!({ "title": " A\u{202e}b\n c ", "description": "", "subject": ["x"], "type": "shop" })
    ),
    About {
      title: Some("A b c".into()),
      ..About::default()
    }
  );
  assert_eq!(
    about(serde_json::json!({ "title": "é".repeat(200), "type": "site" })),
    About {
      title: Some("é".repeat(128)),
      kind: Some("site".into()),
      ..About::default()
    }
  );
  assert_eq!(about(serde_json::json!(["title"])), About::default());
  assert_eq!(dublin_core(None), About::default());
}

/// The ids of a page of files.
fn files(
  context: &Context,
  types: Option<&str>,
  before: Option<&str>,
  limit: usize,
) -> (Vec<InscriptionId>, bool) {
  let page = context
    .index
    .ni_files(&FileTypes::parse(types).unwrap(), before, limit)
    .unwrap()
    .unwrap()
    .unwrap();
  (page.files.iter().map(|file| file.id).collect(), page.more)
}

#[test]
fn files_are_listed_by_their_type_newest_first() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(1);
  let file =
    |content_type: &str, body: &str| reveal(&context, &[], inscription(content_type, body)).0;
  let png = file("image/png", "png");
  let gif = file("image/gif", "gif!");
  let script = file("application/javascript", "let a");
  let page = file("text/html;charset=utf-8", "<p>");
  let zip = file("application/zip", "zip");
  let bmp = file("image/bmp", "bmp");
  // not files: an inscription that points at another's body, and one with nothing in it
  reveal(
    &context,
    &[],
    Inscription {
      content_type: Some("image/png".into()),
      delegate: Some(png.value()),
      ..default()
    },
  );
  file("image/png", "");
  let later = file("IMAGE/PNG", "png two");

  assert_eq!(
    files(&context, Some("image"), None, 10),
    (vec![later, bmp, gif, png], false)
  );
  assert_eq!(
    files(&context, Some("image/png"), None, 10),
    (vec![later, png], false)
  );
  assert_eq!(
    files(&context, Some("code"), None, 10),
    (vec![page, script], false)
  );
  // a type nobody named is kept as itself, under the kind it says
  assert_eq!(
    files(&context, Some("image/bmp"), None, 10),
    (vec![bmp], false)
  );
  assert_eq!(
    files(&context, Some("archive"), None, 10),
    (vec![zip], false)
  );
  for none in ["font", "other", "application/x-nes-rom"] {
    assert_eq!(files(&context, Some(none), None, 10), (vec![], false));
  }

  // every file, a page at a time
  assert_eq!(files(&context, None, None, 2), (vec![later, bmp], true));
  assert_eq!(
    files(&context, None, Some(&bmp.to_string()), 1),
    (vec![zip], true)
  );
  assert_eq!(
    files(&context, None, Some(&zip.to_string()), 2),
    (vec![page, script], true)
  );
  assert_eq!(
    files(&context, None, Some(&script.to_string()), 2),
    (vec![gif, png], false)
  );
  for before in ["nope", &inscription_id(9).to_string()] {
    assert!(
      context
        .index
        .ni_files(&FileTypes::parse(None).unwrap(), Some(before), 2)
        .unwrap()
        .unwrap()
        .is_err(),
      "{before}"
    );
  }

  // what a file says of itself
  let newest = context
    .index
    .ni_files(&FileTypes::parse(Some("image")).unwrap(), None, 1)
    .unwrap()
    .unwrap()
    .unwrap()
    .files
    .remove(0);
  assert_eq!(
    (newest.media.as_str(), newest.kind, newest.bytes),
    ("image/png", FileKind::Image, 7)
  );

  assert_eq!(
    context
      .index
      .ni_file_types()
      .unwrap()
      .unwrap()
      .kinds
      .iter()
      .map(|shelf| {
        let types = shelf.types.iter().map(|of| (of.media.as_str(), of.count));
        (shelf.kind, shelf.count, types.collect())
      })
      .collect::<Vec<(FileKind, u64, Vec<(&str, u64)>)>>(),
    [
      (
        FileKind::Image,
        4,
        vec![("image/png", 2), ("image/bmp", 1), ("image/gif", 1)]
      ),
      (
        FileKind::Code,
        2,
        vec![("text/html", 1), ("text/javascript", 1)]
      ),
      (FileKind::Archive, 1, vec![("application/zip", 1)]),
    ]
  );
}

#[test]
fn a_protocols_messages_are_kept_off_the_shelves() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(1);
  let file =
    |content_type: &str, body: &str| reveal(&context, &[], inscription(content_type, body)).0;
  let mint = file(
    "text/plain;charset=utf-8",
    r#"{"p":"ltc-20","op":"mint","tick":"lite","amt":"1000"}"#,
  );
  let name = file("text/plain", " 1.bitmap\n");
  let own = file("application/json", r#"{"p":"ni","op":"nothing ni knows"}"#);
  // files all the same: a text that is no name, JSON without the mark or with one that is no text, a script
  let note = file("text/plain", "gm");
  let data = file("application/json", r#"{"a":1}"#);
  let odd = file("application/json", r#"{"p":1}"#);
  let script = file("text/javascript", r#"{"p":"ltc-20"}"#);

  assert_eq!(
    files(&context, Some("op"), None, 10),
    (vec![own, name, mint], false)
  );
  assert_eq!(files(&context, Some("text"), None, 10), (vec![note], false));
  assert_eq!(
    files(&context, Some("data"), None, 10),
    (vec![odd, data], false)
  );
  assert_eq!(
    files(&context, Some("code"), None, 10),
    (vec![script], false)
  );
}

#[test]
fn a_reorg_takes_its_files_along() {
  let mut context = Context::builder().arg("--index-ni").build();
  context.index.set_durability(redb::Durability::Immediate);
  context.mine_blocks(2);
  let kept = reveal(&context, &[], inscription("image/gif", "kept")).0;
  reveal(&context, &[], inscription("image/gif", "gone"));
  context.core.invalidate_tip();
  context.mine_blocks(2);
  assert_eq!(
    files(&context, Some("image/gif"), None, 10),
    (vec![kept], false)
  );
  assert_eq!(
    context.index.ni_file_types().unwrap().unwrap().kinds[0].count,
    1
  );
}

/// A transaction of these inputs (each with its witness) and outputs, mined in a block of its own.
fn send(context: &Context, inputs: &[(OutPoint, Witness)], outputs: &[(ScriptBuf, u64)]) -> Txid {
  let tx = Transaction {
    version: Version(2),
    lock_time: LockTime::ZERO,
    input: inputs
      .iter()
      .map(|(previous_output, witness)| TxIn {
        previous_output: *previous_output,
        script_sig: ScriptBuf::new(),
        sequence: Sequence::MAX,
        witness: witness.clone(),
      })
      .collect(),
    output: outputs
      .iter()
      .map(|(script_pubkey, value)| TxOut {
        value: Amount::from_sat(*value),
        script_pubkey: script_pubkey.clone(),
      })
      .collect(),
  };
  let txid = tx.compute_txid();
  context.core.state().mempool.push(tx);
  context.mine_blocks(1);
  txid
}

/// The tip's coinbase: a coin nothing is inscribed on.
fn fresh(context: &Context) -> OutPoint {
  let tip = usize::try_from(context.index.block_count().unwrap()).unwrap() - 1;
  OutPoint::new(context.core.tx(tip, 0).compute_txid(), 0)
}

fn ltc20(body: &str) -> Witness {
  inscription("text/plain;charset=utf-8", body).to_witness()
}

fn balances(context: &Context, address: &str) -> Vec<(String, String, String)> {
  context
    .index
    .ni_ltc20_balances(address)
    .unwrap()
    .unwrap()
    .into_iter()
    .map(|held| (held.tick, held.available, held.transferable))
    .collect()
}

#[test]
fn ltc20_counts_as_ord20_indexer_does() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(1);
  let script = |n: u8| ScriptBuf::new_p2wpkh(&WPubkeyHash::from_byte_array([n; 20]));
  let address = |n: u8| {
    Chain::Regtest
      .address_from_script(&script(n))
      .unwrap()
      .to_string()
  };
  let (a, b, c) = (script(1), script(2), script(3));
  let op_return = ScriptBuf::from_bytes(vec![0x6a]);
  let message = |body: &str| ltc20(body);
  // inscription 0 never counts (the reference reads numbers above 0)
  send(
    &context,
    &[(
      OutPoint::new(context.core.tx(1, 0).compute_txid(), 0),
      message(r#"{"p":"ltc-20","op":"deploy","tick":"zero","max":"1"}"#),
    )],
    &[(a.clone(), 10_000)],
  );
  assert_eq!(context.index.ni_ltc20("zero").unwrap().unwrap(), None);
  let coinbase = OutPoint::new(context.core.tx(2, 0).compute_txid(), 0);

  // deploy: 4 bytes, 2 decimals, 600 a mint; another of the same tick, any case, loses
  let deploy = send(
    &context,
    &[(
      coinbase,
      message(r#"{"p":"ltc-20","op":"deploy","tick":"LITE","max":"1000","lim":"600","dec":2}"#),
    )],
    &[(a.clone(), 10_000), (b.clone(), 5_000)],
  );
  send(
    &context,
    &[(
      fresh(&context),
      message(r#"{"p":"ltc-20","op":"deploy","tick":"lite","max":"5"}"#),
    )],
    &[(b.clone(), 5_000)],
  );
  let token = context.index.ni_ltc20("Lite").unwrap().unwrap().unwrap();
  assert_eq!(
    (
      token.id.txid,
      token.max.as_str(),
      token.lim.as_str(),
      token.dec
    ),
    (deploy, "1000", "600", 2)
  );

  // mints: to the first output that has an address (the OP_RETURN skipped); over the limit or with too many
  // decimals, none; the last gets what is left; then none
  send(
    &context,
    &[(
      fresh(&context),
      message(r#"{"p":"ltc-20","op":"mint","tick":"lite","amt":"600"}"#),
    )],
    &[(op_return.clone(), 0), (a.clone(), 10_000)],
  );
  send(
    &context,
    &[(
      fresh(&context),
      message(r#"{"p":"ltc-20","op":"mint","tick":"lite","amt":"601"}"#),
    )],
    &[(a.clone(), 10_000)],
  );
  send(
    &context,
    &[(
      fresh(&context),
      message(r#"{"p":"ltc-20","op":"mint","tick":"lite","amt":"1.234"}"#),
    )],
    &[(a.clone(), 10_000)],
  );
  send(
    &context,
    &[(
      fresh(&context),
      message(r#"{"p":"ltc-20","op":"mint","tick":"lite","amt":600}"#),
    )],
    &[(b.clone(), 5_000)],
  );
  let spent = send(
    &context,
    &[(
      fresh(&context),
      message(r#"{"p":"ltc-20","op":"mint","tick":"lite","amt":"1"}"#),
    )],
    &[(b.clone(), 5_000)],
  );
  assert_eq!(
    balances(&context, &address(1)),
    [("lite".into(), "600".into(), "0".into())]
  );
  assert_eq!(
    balances(&context, &address(2)),
    [("lite".into(), "400".into(), "0".into())]
  );
  let token = context.index.ni_ltc20("lite").unwrap().unwrap().unwrap();
  assert_eq!(
    (token.minted.as_str(), token.holders, token.mints),
    ("1000", 2, 2)
  );

  // a transfer: written, then sent from input 1 past 5,000 of input 0's value, so to the second output (c)
  let transfer = send(
    &context,
    &[(
      fresh(&context),
      message(r#"{"p":"ltc-20","op":"transfer","tick":"lite","amt":"250"}"#),
    )],
    &[(a.clone(), 10_000)],
  );
  // more than is available: no transfer
  send(
    &context,
    &[(
      fresh(&context),
      message(r#"{"p":"ltc-20","op":"transfer","tick":"lite","amt":"500"}"#),
    )],
    &[(a.clone(), 10_000)],
  );
  assert_eq!(
    balances(&context, &address(1)),
    [("lite".into(), "350".into(), "250".into())]
  );
  // waiting to be sent: by the output it was made on, and among the sender's (the refused one is neither)
  let waiting = context
    .index
    .ni_ltc20_transfer(OutPoint::new(transfer, 0))
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!(
    (
      waiting.tick.as_str(),
      waiting.amount.as_str(),
      waiting.sender.as_str()
    ),
    ("lite", "250", address(1).as_str())
  );
  assert_eq!(
    waiting.inscription,
    InscriptionId {
      txid: transfer,
      index: 0
    }
  );
  assert_eq!(
    context
      .index
      .ni_ltc20_transfers(&address(1), 10)
      .unwrap()
      .unwrap(),
    [waiting]
  );
  assert!(
    context
      .index
      .ni_ltc20_transfers(&address(2), 10)
      .unwrap()
      .unwrap()
      .is_empty()
  );
  let sent = send(
    &context,
    &[
      (OutPoint::new(spent, 0), Witness::new()),
      (OutPoint::new(transfer, 0), Witness::new()),
    ],
    &[(b.clone(), 3_000), (c.clone(), 12_000)],
  );
  assert_eq!(
    balances(&context, &address(1)),
    [("lite".into(), "350".into(), "0".into())]
  );
  assert_eq!(
    balances(&context, &address(3)),
    [("lite".into(), "250".into(), "0".into())]
  );
  // sent: no longer waiting
  assert_eq!(
    context
      .index
      .ni_ltc20_transfer(OutPoint::new(transfer, 0))
      .unwrap()
      .unwrap(),
    None
  );
  assert!(
    context
      .index
      .ni_ltc20_transfers(&address(1), 10)
      .unwrap()
      .unwrap()
      .is_empty()
  );
  // sent again: nothing more
  send(
    &context,
    &[(OutPoint::new(sent, 1), Witness::new())],
    &[(a.clone(), 12_000)],
  );
  assert_eq!(
    balances(&context, &address(3)),
    [("lite".into(), "250".into(), "0".into())]
  );

  // from input 0 the first address gets it: b, though the sat itself goes to the OP_RETURN
  let all = send(
    &context,
    &[(
      fresh(&context),
      message(r#"{"p":"ltc-20","op":"transfer","tick":"lite","amt":"350"}"#),
    )],
    &[(a.clone(), 10_000)],
  );
  send(
    &context,
    &[(OutPoint::new(all, 0), Witness::new())],
    &[(op_return.clone(), 0), (b.clone(), 10_000)],
  );
  assert_eq!(balances(&context, &address(1)), []);
  assert_eq!(
    balances(&context, &address(2)),
    [("lite".into(), "750".into(), "0".into())]
  );

  // past the last output: back to the sender
  let back = send(
    &context,
    &[(
      fresh(&context),
      message(r#"{"p":"ltc-20","op":"transfer","tick":"lite","amt":"100"}"#),
    )],
    &[(b.clone(), 3_000)],
  );
  let big = send(
    &context,
    &[(fresh(&context), Witness::new())],
    &[(c.clone(), 50_000)],
  );
  send(
    &context,
    &[
      (OutPoint::new(big, 0), Witness::new()),
      (OutPoint::new(back, 0), Witness::new()),
    ],
    &[(a.clone(), 1_000)],
  );
  assert_eq!(
    balances(&context, &address(2)),
    [("lite".into(), "750".into(), "0".into())]
  );

  let token = context.index.ni_ltc20("lite").unwrap().unwrap().unwrap();
  // a, b, c; a emptied
  assert_eq!((token.holders, token.transfers), (2, 3));
  let page = context
    .index
    .ni_ltc20_tokens(None, 10)
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!((page.tokens.len(), page.more), (1, false));
}

#[test]
fn ltc20_reads_only_blessed_text_and_json_that_says_ltc20() {
  let context = Context::builder().arg("--index-ni").build();
  context.mine_blocks(1);
  let deploy = |content_type: &str, body: &str| {
    reveal(&context, &[], inscription(content_type, body));
  };
  deploy(
    "image/png",
    r#"{"p":"ltc-20","op":"deploy","tick":"aaaa","max":"1"}"#,
  );
  deploy(
    "application/json",
    r#"{"p":"brc-20","op":"deploy","tick":"bbbb","max":"1"}"#,
  );
  deploy(
    "application/json",
    r#"{"p":"ltc-20","op":"deploy","tick":"ccccc","max":"1"}"#,
  );
  deploy(
    "application/json",
    r#"{"p":"ltc-20","op":"deploy","tick":"dddd","max":"0"}"#,
  );
  deploy(
    "application/json",
    r#"{"p":"ltc-20","op":"deploy","tick":"eeee","max":"1","dec":19}"#,
  );
  deploy(
    "text/plain",
    r#"{"p":"ltc-20 ","op":"deploy","tick":"FFFF","max":"9223372036854775807"}"#,
  );
  deploy(
    "text/plain",
    r#"{"p":"ltc-20","op":"deploy","tick":"gggg","max":"9223372036854775808"}"#,
  );
  let page = context
    .index
    .ni_ltc20_tokens(None, 10)
    .unwrap()
    .unwrap()
    .unwrap();
  assert_eq!(
    page
      .tokens
      .iter()
      .map(|token| token.tick.as_str())
      .collect::<Vec<&str>>(),
    ["ffff"]
  );
  assert_eq!(
    context
      .index
      .ni_ltc20_tokens(Some("nope"), 10)
      .unwrap()
      .unwrap(),
    Err(BadCursor)
  );
}
