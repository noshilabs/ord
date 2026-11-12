// The explorer's NI pages: search, /name/, the NI box on inscription pages, names on address and home pages, and
// --homepage.

use super::*;

fn op(body: &str, parent: Option<InscriptionId>) -> Witness {
  Inscription {
    content_type: Some("application/json".into()),
    body: Some(body.into()),
    parents: parent
      .map(|parent| vec![parent.value()])
      .unwrap_or_default(),
    ..default()
  }
  .to_witness()
}

/// A name with a set, a site root with two versions and a ring, one per block:
///
///   block 2: alice.ltc   block 3: the root   blocks 4 and 5: versions 1 and 2
///   block 6: alice.ltc points to the root   block 7: a ring
struct Fixture {
  server: TestServer,
  registration: InscriptionId,
  root: InscriptionId,
  versions: [InscriptionId; 2],
  set: InscriptionId,
  ring: InscriptionId,
}

impl Fixture {
  fn new() -> Self {
    let server = TestServer::builder()
      .chain(Chain::Regtest)
      .ord_flag("--index-ni")
      .index_addresses()
      .build();
    server.mine_blocks(1);

    let reveal = |inputs: &[(usize, usize, usize, Witness)], index: u32| {
      let txid = server.core.broadcast_tx(TransactionTemplate {
        inputs,
        outputs: inputs.len(),
        output_values: &[50 * COIN_VALUE; 2][..inputs.len()],
        ..default()
      });
      server.mine_blocks(1);
      InscriptionId { txid, index }
    };

    let registration = reveal(
      &[(
        1,
        0,
        0,
        inscription("text/plain;charset=utf-8", "alice.ltc").to_witness(),
      )],
      0,
    );
    let root = reveal(
      &[(
        2,
        0,
        0,
        inscription("text/html", "<h1>hi</h1>").to_witness(),
      )],
      0,
    );
    let commit = |tree: &str, message: &str, block| {
      let body = format!(r#"{{"p":"ni","op":"commit","tree":{tree},"message":"{message}"}}"#);
      reveal(
        &[
          (block, 1, 0, Witness::new()),
          (block, 0, 0, op(&body, Some(root))),
        ],
        0,
      )
    };
    let index = format!(r#"{{"index.html":"{}"}}"#, inscription_id(1));
    let first = commit(&index, "first", 3);
    let tree = format!(
      r#"{{"index.html":"{}","about.html":"{}"}}"#,
      inscription_id(2),
      inscription_id(3)
    );
    let second = commit(&tree, "add about page", 4);
    let set =
      format!(r#"{{"p":"ni","op":"set","site":"{root}","records":{{"ltc":"rltc1example"}}}}"#);
    let set = reveal(
      &[
        (2, 1, 0, Witness::new()),
        (5, 0, 0, op(&set, Some(registration))),
      ],
      0,
    );
    let ring = reveal(
      &[(
        6,
        0,
        0,
        op(
          r#"{"p":"ni","op":"ring","title":"Area 51","members":["alice.ltc"]}"#,
          None,
        ),
      )],
      0,
    );

    Self {
      server,
      registration,
      root,
      versions: [first, second],
      set,
      ring,
    }
  }

  /// the address that holds the registration: the set's transaction spent it to output 0
  fn owner(&self) -> Address {
    self.server.core.address(OutPoint {
      txid: self.set.txid,
      vout: 0,
    })
  }
}

#[test]
fn without_index_ni_the_server_is_upstream_ord() {
  let server = TestServer::builder().chain(Chain::Regtest).build();
  server.mine_blocks(1);
  let txid = server.core.broadcast_tx(TransactionTemplate {
    inputs: &[(
      1,
      0,
      0,
      inscription("text/plain;charset=utf-8", "alice.ltc").to_witness(),
    )],
    ..default()
  });
  server.mine_blocks(1);
  for path in [
    "/name/alice.ltc",
    "/ni/alice.ltc/",
    "/ni/api/status",
    "/ni/api/name/alice.ltc",
    "/r/ni/name/alice.ltc",
  ] {
    assert_eq!(server.get(path).status(), StatusCode::NOT_FOUND, "{path}");
  }
  // a name is any other text to the search box, and the pages and the stylesheet are ord's
  server.assert_redirect("/search/alice.ltc", "/sat/alice.ltc");
  for path in ["/", &format!("/inscription/{txid}i0")] {
    let page = server.get(path).text().unwrap();
    assert!(!page.contains("class=ni"), "{path}");
  }
  let css = server.get("/static/index.css").text().unwrap();
  assert_eq!(css, include_str!("../../../../static/index.css"));
  assert!(!css.contains("The New Internet"));
}

#[test]
fn with_index_ni_the_stylesheet_ends_with_nis_look() {
  let fixture = Fixture::new();
  let css = fixture.server.get("/static/index.css").text().unwrap();
  assert!(css.starts_with(include_str!("../../../../static/index.css")));
  assert!(css.ends_with(include_str!("../../../../static/ni.css")));
}

#[test]
fn sites_domain_needs_index_ni() {
  let server = TestServer::builder().chain(Chain::Regtest).build();
  let err = ni::layer(Router::new(), &server.index, Some("sites.test"))
    .err()
    .unwrap();
  assert!(err.to_string().contains("--index-ni"), "{err}");
}

#[test]
fn search_sends_names_to_their_page_and_keeps_sats() {
  let server = TestServer::builder()
    .chain(Chain::Regtest)
    .ord_flag("--index-ni")
    .build();
  server.assert_redirect("/search/alice.ltc", "/name/alice.ltc");
  server.assert_redirect("/search?query=+Alice.ltc+", "/name/alice.ltc");
  server.assert_redirect("/search/bob-1.litecoin", "/name/bob-1.litecoin");
  // a real domain is not a name, so it goes where ord sends any other text
  server.assert_redirect("/search/bob-1.com", "/sat/bob-1.com");
  server.assert_redirect("/search/100.5", "/sat/100.5");
  server.assert_redirect("/search?query=0.0", "/sat/0.0");
  server.assert_redirect("/search/0°1′2″3‴", "/sat/0°1′2″3‴");
  server.assert_redirect("/search/50%25", "/sat/50%");
  server.assert_redirect("/search/abc", "/sat/abc");
  server.assert_redirect("/search/ALICE.LTC", "/rune/ALICE.LTC");
}

#[test]
fn name_page() {
  let fixture = Fixture::new();
  let server = &fixture.server;
  let owner = fixture.owner();

  server.assert_response_regex(
    "/name/alice.ltc",
    StatusCode::OK,
    format!(
      r".*<title>alice.ltc</title>.*<h1>alice.ltc</h1>
<dl>
  <dt>status</dt>
  <dd>registered</dd>
  <dt>registration</dt>
  <dd><a href=/inscription/{}>inscription 0</a>,
    block 2</dd>
  <dt>owner</dt>
  <dd><a class=collapse href=/address/{owner}>{owner}</a></dd>
  <dt>points to</dt>
  <dd><a class=collapse href=/inscription/{root}>{root}</a></dd>
  <dd>a site with 2 versions</dd>
  <dd><a class=visit href=/ni/alice.ltc/>Visit alice.ltc</a></dd>
  <dt>records</dt>
  <dd>
    <dl>
      <dt>ltc</dt>
      <dd class=collapse>rltc1example</dd>
    </dl>
  </dd>
  <dt>history</dt>
  <dd>
    <ol reversed>
      <li>block 6: points to <a class=collapse href=/inscription/{root}>{root}</a>
        \(<a href=/inscription/{set}>inscription -3</a>\)</li>
    </ol>
  </dd>
</dl>.*",
      fixture.registration,
      root = fixture.root,
      set = fixture.set,
    ),
  );

  let json = server.get_json::<serde_json::Value>("/name/alice.ltc");
  assert_eq!(json["status"], "registered");
  assert_eq!(json["name"], "alice.ltc");
  assert_eq!(json["registration"]["owner"], owner.to_string());
  assert_eq!(json["set"]["site"], fixture.root.to_string());
  assert_eq!(json["history"][0]["id"], fixture.set.to_string());

  server.assert_redirect("/name/Alice.LTC", "/name/alice.ltc");
  server.assert_response_regex(
    "/name/bob.ltc",
    StatusCode::NOT_FOUND,
    ".*<h1>bob.ltc</h1>.*<dd>available</dd>.*<pre>ni name register bob.ltc.*",
  );
  server.assert_response_regex("/name/bob", StatusCode::BAD_REQUEST, ".*not a name.*");
}

#[test]
fn inscription_pages_say_what_they_are_to_ni() {
  let fixture = Fixture::new();
  let server = &fixture.server;
  let root = fixture.root;

  server.assert_response_regex(
    format!("/inscription/{}", fixture.registration),
    StatusCode::OK,
    r".*<h1>Inscription 0</h1>
<ul class=ni>
  <li>Name registration: <a href=/name/alice.ltc>alice.ltc</a>,
    the first, so it holds the name</li>
</ul>
<div class=inscription>.*",
  );
  server.assert_response_regex(
    format!("/inscription/{}", fixture.set),
    StatusCode::OK,
    format!(
      r".*<li>Points <a href=/name/alice.ltc>alice.ltc</a> to <a class=collapse href=/inscription/{root}>{root}</a>
    · <a href=/ni/alice.ltc/>Visit</a></li>.*"
    ),
  );
  server.assert_response_regex(
    format!("/inscription/{root}"),
    StatusCode::OK,
    format!(r".*<li>Site root: 2 versions · <a href=/ni/{root}/>Visit</a></li>.*"),
  );
  server.assert_response_regex(
    format!("/inscription/{}", fixture.versions[0]),
    StatusCode::OK,
    format!(
      r".*<li>Version 1 of <a href=/inscription/{root}>site 1</a>:
    first · <a href=/ni/{root}@1/>Visit</a>
    <div class=monospace>\+index.html</div>.*"
    ),
  );
  server.assert_response_regex(
    format!("/inscription/{}", fixture.versions[1]),
    StatusCode::OK,
    format!(
      r".*<li>Version 2 of <a href=/inscription/{root}>site 1</a>:
    add about page · <a href=/ni/{root}@2/>Visit</a>
    <div class=monospace>\+about.html ~index.html</div>.*"
    ),
  );
  server.assert_response_regex(
    format!("/inscription/{}", fixture.ring),
    StatusCode::OK,
    r".*<li>Webring: Area 51, 1 member</li>.*",
  );
}

#[test]
fn a_registration_that_lost_says_who_won() {
  let fixture = Fixture::new();
  let server = &fixture.server;
  let txid = server.core.broadcast_tx(TransactionTemplate {
    inputs: &[(
      7,
      0,
      0,
      inscription("text/plain;charset=utf-8", "alice.ltc").to_witness(),
    )],
    ..default()
  });
  server.mine_blocks(1);
  server.assert_response_regex(
    format!("/inscription/{txid}i0"),
    StatusCode::OK,
    format!(
      r".*<li>Name registration: <a href=/name/alice.ltc>alice.ltc</a>,
    not counted: <a href=/inscription/{}>inscription 0</a> has the name</li>.*",
      fixture.registration
    ),
  );
}

#[test]
fn address_page_lists_names() {
  let fixture = Fixture::new();
  let owner = fixture.owner();
  fixture.server.assert_response_regex(
    format!("/address/{owner}"),
    StatusCode::OK,
    format!(
      r".*<h1>Address {owner}</h1>
<section class=ni>
  <h2>Names</h2>
  <ul class=ni-names>
    <li><a href=/name/alice.ltc>alice.ltc</a></li>
  </ul>
</section>
<dl>.*"
    ),
  );
}

#[test]
fn home_page_has_name_search_and_new_names() {
  let fixture = Fixture::new();
  fixture.server.assert_response_regex(
    "/",
    StatusCode::OK,
    r".*<form class=ni-search action=/search method=get>.*<h2>New names</h2>
  <ul class=ni-names>
    <li><a href=/name/alice.ltc>alice.ltc</a> <small>block 2</small></li>
  </ul>
</section>
<h1>Latest Inscriptions</h1>.*",
  );
}

#[test]
fn homepage_serves_an_inscription_at_root() {
  let server = TestServer::builder()
    .chain(Chain::Regtest)
    .server_option("--homepage", &inscription_id(1).to_string())
    .build();
  // not on this chain
  assert_eq!(server.get("/").status(), StatusCode::NOT_FOUND);

  let core = mockcore::builder()
    .network(Chain::Regtest.network())
    .build();
  core.mine_blocks(1);
  let txid = core.broadcast_tx(TransactionTemplate {
    inputs: &[(
      1,
      0,
      0,
      inscription("text/html", "<h1>home</h1>").to_witness(),
    )],
    ..default()
  });
  core.mine_blocks(1);
  let server = TestServer::builder()
    .core(core)
    .chain(Chain::Regtest)
    .server_option("--homepage", &format!("{txid}i0"))
    .build();
  let response = server.get("/");
  assert_eq!(response.status(), StatusCode::OK);
  assert_eq!(response.text().unwrap(), "<h1>home</h1>");
  server.assert_response_regex("/blocks", StatusCode::OK, ".*<h1>Blocks</h1>.*");
}
