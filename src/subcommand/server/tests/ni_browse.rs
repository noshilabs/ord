// The gateway for the browser: guestbooks, the feed, webrings and their links, random sites, search, the pages that
// say why nothing is there, and site hosts.

use {super::*, reqwest::redirect::Policy};

/// alice.ltc pointing at a site whose root is its own index.html, in a ring both ways; bob.ltc with no site, signing
/// alice's guestbook as bob.ltc, and an anonymous sign:
///
///   block 2: alice.ltc   3: bob.ltc   4: the root   5: version 1   6: alice.ltc → the root   7: the ring
///   8: version 2, in the ring   9: bob.ltc signs   10: an anonymous sign
struct Fixture {
  server: TestServer,
  site: InscriptionId,
  ring: InscriptionId,
  signs: [InscriptionId; 2],
}

fn op(body: &str, parents: &[InscriptionId]) -> Witness {
  Inscription {
    content_type: Some("application/json".into()),
    body: Some(body.into()),
    parents: parents.iter().map(|parent| parent.value()).collect(),
    ..default()
  }
  .to_witness()
}

impl Fixture {
  fn new(builder: Builder) -> Self {
    let server = builder.chain(Chain::Regtest).ord_flag("--index-ni").build();
    server.mine_blocks(1);
    // one transaction a block, funded by the tip's coinbase; what it spends ends up at (height, 1, 0)
    let reveal = |spend: &[(usize, usize, usize)], witness: Witness| {
      let tip = usize::try_from(server.index.block_count().unwrap()).unwrap() - 1;
      let mut inputs = spend
        .iter()
        .map(|&(block, tx, vout)| (block, tx, vout, Witness::new()))
        .collect::<Vec<(usize, usize, usize, Witness)>>();
      inputs.push((tip, 0, 0, witness));
      let txid = server.core.broadcast_tx(TransactionTemplate {
        inputs: &inputs,
        ..default()
      });
      server.mine_blocks(1);
      InscriptionId { txid, index: 0 }
    };
    let alice = reveal(
      &[],
      inscription("text/plain;charset=utf-8", "alice.ltc").to_witness(),
    );
    let bob = reveal(
      &[],
      inscription("text/plain;charset=utf-8", "bob.ltc").to_witness(),
    );
    let site = reveal(
      &[],
      inscription(
        "text/html;charset=utf-8",
        "<!doctype html><title>Alice's Aquarium</title><h1>Fish!</h1>",
      )
      .to_witness(),
    );
    let commit = |rings: &str| {
      format!(r#"{{"p":"ni","op":"commit","tree":{{"index.html":"{site}"}}{rings}}}"#)
    };
    reveal(&[(4, 1, 0)], op(&commit(""), &[site]));
    reveal(
      &[(2, 1, 0)],
      op(
        &format!(r#"{{"p":"ni","op":"set","site":"{site}"}}"#),
        &[alice],
      ),
    );
    let ring = reveal(
      &[],
      op(
        r#"{"p":"ni","op":"ring","title":"Fish Tanks","members":["alice.ltc"]}"#,
        &[],
      ),
    );
    reveal(
      &[(5, 1, 0)],
      op(&commit(&format!(r#","rings":["{ring}"]"#)), &[site]),
    );
    let sign = |name: &str, message: &str| {
      format!(r#"{{"p":"ni","op":"sign","site":"{site}"{name},"message":"{message}"}}"#)
    };
    let named = reveal(
      &[(3, 1, 0)],
      op(&sign(r#","name":"bob.ltc""#, "Hi Alice!"), &[bob]),
    );
    let anonymous = reveal(&[], op(&sign("", "Nice fish"), &[]));
    Self {
      server,
      site,
      ring,
      signs: [named, anonymous],
    }
  }

  fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
      .redirect(Policy::none())
      .build()
      .unwrap()
  }

  fn get(&self, path: &str, headers: &[(&str, &str)]) -> reqwest::blocking::Response {
    let mut request = Self::client().get(self.server.join_url(path));
    for (name, value) in headers {
      request = request.header(*name, *value);
    }
    request.send().unwrap()
  }

  fn json(&self, path: &str) -> serde_json::Value {
    let response = self.get(path, &[]);
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    response.json().unwrap()
  }
}

#[test]
fn the_api_for_the_browser() {
  let fixture = Fixture::new(TestServer::builder());
  let site = fixture.site.to_string();
  let [named, anonymous] = fixture.signs;

  let status = fixture.json("/ni/api/status");
  assert_eq!(
    (
      &status["names"],
      &status["sites"],
      &status["rings"],
      &status["signs"]
    ),
    (
      &serde_json::json!(2),
      &serde_json::json!(1),
      &serde_json::json!(1),
      &serde_json::json!(2)
    )
  );

  let book = fixture.json("/ni/api/guestbook/alice.ltc");
  assert_eq!(book["site"], site);
  assert_eq!(book["name"], "alice.ltc");
  assert_eq!(
    book["rules"],
    serde_json::json!({ "id": null, "signers": "anyone", "hide": [] })
  );
  assert_eq!(book["entries"][0]["id"], anonymous.to_string());
  assert_eq!(book["entries"][0]["name"], serde_json::Value::Null);
  assert_eq!(book["entries"][1]["id"], named.to_string());
  assert_eq!(book["entries"][1]["name"], "bob.ltc");
  assert_eq!(book["entries"][1]["message"], "Hi Alice!");
  assert_eq!(
    (&book["count"], &book["more"]),
    (&serde_json::json!(2), &serde_json::json!(false))
  );
  let page = fixture.json(&format!(
    "/r/ni/guestbook/{site}?limit=1&before={anonymous}"
  ));
  assert_eq!(page["entries"][0]["id"], named.to_string());
  assert_eq!(page["name"], serde_json::Value::Null);
  for (path, status) in [
    (
      "/ni/api/guestbook/alice.ltc?limit=0",
      StatusCode::BAD_REQUEST,
    ),
    (
      "/ni/api/guestbook/alice.ltc?before=x",
      StatusCode::BAD_REQUEST,
    ),
    ("/ni/api/guestbook/bob.ltc", StatusCode::NOT_FOUND),
    ("/ni/api/guestbook/carol.ltc", StatusCode::NOT_FOUND),
  ] {
    assert_eq!(fixture.get(path, &[]).status(), status, "{path}");
  }

  let feed = fixture.json("/ni/api/new");
  assert_eq!(
    feed["items"]
      .as_array()
      .unwrap()
      .iter()
      .map(|item| item["kind"].as_str().unwrap())
      .collect::<Vec<&str>>(),
    ["version", "ring", "site"]
  );
  assert_eq!(feed["items"][0]["title"], "Alice's Aquarium");
  assert_eq!(fixture.json("/ni/api/new?limit=1")["more"], true);
  assert_eq!(
    fixture.get("/ni/api/new?before=nope", &[]).status(),
    StatusCode::BAD_REQUEST
  );

  // the root is the one page among the files; everything else here is plain text names and JSON ops, kept apart
  let pages = fixture.json("/ni/api/files?type=text/html");
  assert_eq!(pages["files"][0]["type"], "text/html");
  assert_eq!(pages["files"][0]["kind"], "code");
  assert!(
    pages["files"]
      .as_array()
      .unwrap()
      .iter()
      .any(|file| file["id"] == fixture.site.to_string())
  );
  assert_eq!(fixture.json("/ni/api/files?limit=1")["more"], true);
  assert!(
    fixture.json("/ni/api/files/types")["kinds"]
      .as_array()
      .unwrap()
      .iter()
      .any(|shelf| shelf["kind"] == "op" && shelf["types"][0]["type"] == "op")
  );
  for path in [
    "/ni/api/files?type=nope",
    "/ni/api/files?before=nope",
    "/ni/api/files?limit=0",
  ] {
    assert_eq!(
      fixture.get(path, &[]).status(),
      StatusCode::BAD_REQUEST,
      "{path}"
    );
  }

  let rings = fixture.json("/ni/api/rings");
  assert_eq!(rings["rings"][0]["id"], fixture.ring.to_string());
  assert_eq!(rings["rings"][0]["members"], 1);
  assert_eq!(rings["more"], false);
  let number = rings["rings"][0]["number"].clone();
  assert_eq!(
    fixture.json(&format!("/ni/api/rings?before={number}")),
    serde_json::json!({ "rings": [], "more": false })
  );
  assert_eq!(
    fixture.get("/ni/api/rings?before=x", &[]).status(),
    StatusCode::BAD_REQUEST
  );
  let ring = fixture.json(&format!("/ni/api/ring/{number}"));
  assert_eq!(ring["id"], fixture.ring.to_string());
  assert_eq!(
    ring["members"],
    serde_json::json!([{ "site": site, "name": "alice.ltc", "title": "Alice's Aquarium" }])
  );
  assert_eq!(ring["asking"], serde_json::json!([]));
  assert_eq!(
    fixture.json(&format!("/ni/api/site/{site}"))["names"],
    serde_json::json!(["alice.ltc"])
  );
  let site_rings = fixture.json(&format!("/ni/api/site/{site}/rings"));
  assert_eq!(
    site_rings,
    serde_json::json!({ "site": site, "rings": [{ "id": fixture.ring, "number": number, "title": "Fish Tanks",
      "members": 1, "member": true, "prev": "alice.ltc", "next": "alice.ltc" }] })
  );

  let random = fixture.json("/ni/api/random?not=bob.ltc");
  assert_eq!(
    (&random["site"], &random["name"]),
    (&serde_json::json!(site), &serde_json::json!("alice.ltc"))
  );
  assert_eq!(
    fixture.get("/ni/api/random?not=alice.ltc", &[]).status(),
    StatusCode::NOT_FOUND
  );

  let search = fixture.json("/ni/api/search?q=+Fish+");
  assert_eq!(search["q"], "fish");
  assert_eq!(search["sites"], serde_json::json!([]));
  assert_eq!(search["rings"][0]["title"], "Fish Tanks");
  assert_eq!(
    fixture.json("/ni/api/search?q=aquarium")["sites"][0]["site"],
    site
  );
  assert_eq!(
    fixture.json("/ni/api/search?q=bo")["names"][0]["name"],
    "bob.ltc"
  );
  assert_eq!(
    fixture.get("/ni/api/search?q=", &[]).status(),
    StatusCode::BAD_REQUEST
  );
}

#[test]
fn ring_links_go_to_the_members() {
  let fixture = Fixture::new(TestServer::builder());
  let ring = fixture.ring;
  let number = fixture.json("/ni/api/rings")["rings"][0]["number"].to_string();
  for which in ["next", "prev", "random"] {
    for ring in [ring.to_string(), number.clone()] {
      let response = fixture.get(&format!("/ni/ring/{ring}/{which}?from=alice.ltc"), &[]);
      assert_eq!(response.status(), StatusCode::FOUND, "{which}");
      assert_eq!(response.headers()[header::LOCATION], "/ni/alice.ltc/");
    }
  }
  let list = fixture.get(&format!("/ni/ring/{ring}/list"), &[]);
  assert_eq!(list.status(), StatusCode::OK);
  let list = list.text().unwrap();
  assert!(
    list.contains(r#"<li><a href="/ni/alice.ltc/">alice.ltc</a></li>"#),
    "{list}"
  );
  assert!(list.contains("The Fish Tanks webring"), "{list}");
  assert_eq!(
    fixture
      .get(&format!("/ni/ring/{}/next", fixture.site), &[])
      .status(),
    StatusCode::NOT_FOUND
  );
  let random = fixture.get("/ni/random", &[]);
  assert_eq!(random.status(), StatusCode::FOUND);
  assert_eq!(random.headers()[header::LOCATION], "/ni/alice.ltc/");
}

#[test]
fn missing_pages_say_why() {
  let fixture = Fixture::new(TestServer::builder());
  for (path, status, says) in [
    ("/ni/carol.ltc/", "free", "ni name register carol.ltc"),
    ("/ni/bob.ltc/", "no-site", "belongs to"),
    (
      "/ni/alice.ltc/nope.html",
      "no-file",
      "There&#39;s no page at alice.ltc/nope.html.",
    ),
    (
      "/ni/alice.ltc@9/",
      "no-version",
      "alice.ltc has no version 9.",
    ),
    ("/ni/nonsense/", "not-a-name", "isn&#39;t a name"),
  ] {
    let response = fixture.get(path, &[]);
    assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    let html = response.text().unwrap();
    assert!(
      html.contains(&format!(r#"<meta name="ni-status" content="{status}">"#)),
      "{path}: {html}"
    );
    assert!(html.contains(says), "{path}: {html}");
  }
}

#[test]
fn site_hosts_give_each_name_its_own_origin() {
  let fixture = Fixture::new(TestServer::builder().server_option("--sites-domain", "sites.test"));
  let site = fixture.site;
  let alice = [("host", "alice-ltc.sites.test")];

  // the explorer sends a name's newest version to its host; pins and roots stay
  let moved = fixture.get("/ni/alice.ltc/about.html?x=1", &[]);
  assert_eq!(moved.status(), StatusCode::FOUND);
  assert_eq!(
    moved.headers()[header::LOCATION],
    "https://alice-ltc.sites.test/about.html?x=1"
  );
  assert_eq!(
    fixture.get("/ni/alice.ltc@1/", &[]).status(),
    StatusCode::OK
  );
  assert_eq!(
    fixture.get(&format!("/ni/{site}/"), &[]).status(),
    StatusCode::OK
  );

  // the host serves the site at /, with its own origin's CSP
  let home = fixture.get("/", &alice);
  assert_eq!(home.status(), StatusCode::OK);
  assert_eq!(
    home
      .headers()
      .get_all(header::CONTENT_SECURITY_POLICY)
      .iter()
      .collect::<Vec<&HeaderValue>>(),
    ["default-src 'self' 'unsafe-eval' 'unsafe-inline' data: blob:"]
  );
  assert!(home.text().unwrap().contains("Alice's Aquarium"));
  // and ord's recursion, sandboxed into an empty origin, the API and its own pins; another name is at its host;
  // nothing of the explorer
  for path in [format!("/content/{site}"), format!("/r/children/{site}")] {
    let response = fixture.get(&path, &alice);
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    assert_eq!(
      response
        .headers()
        .get_all(header::CONTENT_SECURITY_POLICY)
        .iter()
        .collect::<Vec<&HeaderValue>>(),
      [
        "default-src https://alice-ltc.sites.test/content/ https://alice-ltc.sites.test/r/ 'unsafe-eval' \
         'unsafe-inline' data: blob:",
        "sandbox allow-scripts allow-forms allow-popups allow-modals"
      ],
      "{path}"
    );
  }
  assert!(
    !fixture
      .get(&format!("/content/{site}"), &[])
      .headers()
      .get_all(header::CONTENT_SECURITY_POLICY)
      .iter()
      .any(|csp| csp.to_str().unwrap().starts_with("sandbox")),
    "the explorer's own /content/ isn't a site's"
  );
  assert_eq!(
    fixture.get("/ni/api/status", &alice).status(),
    StatusCode::OK
  );
  assert_eq!(
    fixture.get("/ni/alice.ltc@1/", &alice).status(),
    StatusCode::OK
  );
  let bob = fixture.get("/ni/bob.ltc/guestbook.html", &alice);
  assert_eq!(bob.status(), StatusCode::FOUND);
  assert_eq!(
    bob.headers()[header::LOCATION],
    "https://bob-ltc.sites.test/guestbook.html"
  );
  let blocks = fixture.get("/blocks", &alice);
  assert_eq!(blocks.status(), StatusCode::NOT_FOUND);
  assert!(blocks.text().unwrap().contains(r#"content="no-file""#));
  let frame = fixture.get("/.ni/frame", &alice);
  assert_eq!(frame.status(), StatusCode::OK);
  assert!(
    frame
      .text()
      .unwrap()
      .contains("<iframe id=\"site\" src=\"/\"")
  );
  // a host that is no name's
  assert_eq!(
    fixture.get("/", &[("host", "a-b-c.sites.test")]).status(),
    StatusCode::NOT_FOUND
  );
  // ring links lead to the members' hosts
  let next = fixture.get(&format!("/ni/ring/{}/next", fixture.ring), &[]);
  assert_eq!(
    next.headers()[header::LOCATION],
    "https://alice-ltc.sites.test/"
  );
}
