// Runs ni-protocol's test/vectors.json, the cases every NI implementation must agree on. vectors.json here is the
// JavaScript reference's file (packages/protocol/test in The New Internet), whose own tests check the two are the
// same, so this crate builds and tests inside the ord fork alone.

use {ni_protocol::*, serde_json::Value as Json};

const VECTORS: &str = include_str!("vectors.json");

fn vectors() -> Json {
  serde_json::from_str(VECTORS).unwrap()
}

fn body(case: &Json) -> Vec<u8> {
  match case.get("bodyHex") {
    Some(hex) => hex::decode(hex.as_str().unwrap()).unwrap(),
    None => case["body"].as_str().unwrap().as_bytes().to_vec(),
  }
}

fn strings(value: &Json) -> impl Iterator<Item = Option<&str>> {
  value.as_array().unwrap().iter().map(Json::as_str)
}

fn pin(value: &Json) -> Pin {
  match (value.get("v"), value.get("h")) {
    (Some(v), _) => Pin::Version(v.as_u64().unwrap()),
    (_, Some(h)) => Pin::Height(h.as_u64().unwrap()),
    _ => Pin::Head,
  }
}

#[test]
fn ids_and_refs() {
  let v = vectors();
  for s in strings(&v["ids"]["valid"]) {
    assert!(is_inscription_id(s.unwrap()), "{s:?}");
  }
  for s in strings(&v["ids"]["invalid"]).flatten() {
    assert!(!is_inscription_id(s), "{s}");
  }
  for s in strings(&v["ids"]["refs"]["valid"]) {
    assert!(is_ref(s.unwrap()), "{s:?}");
  }
  for s in strings(&v["ids"]["refs"]["invalid"]).flatten() {
    assert!(!is_ref(s), "{s}");
  }
  for case in v["ids"]["resolve"].as_array().unwrap() {
    let reference = case["ref"].as_str().unwrap();
    let got = resolve_ref(reference, case["commit"].as_str().unwrap_or_default());
    assert_eq!(got.as_deref(), case["expected"].as_str(), "{case}");
  }
}

#[test]
fn names() {
  let v = vectors();
  for pair in v["names"]["valid"].as_array().unwrap() {
    let input = pair[0].as_str().unwrap();
    assert_eq!(
      normalize_name(input).as_deref(),
      pair[1].as_str(),
      "{input:?}"
    );
  }
  for input in strings(&v["names"]["invalid"]) {
    assert_eq!(normalize_name(input.unwrap()), None, "{input:?}");
  }
}

#[test]
fn site_hosts() {
  let v = vectors();
  for pair in v["hosts"]["site"].as_array().unwrap() {
    let name = pair[0].as_str().unwrap();
    assert_eq!(site_host(name).as_deref(), pair[1].as_str(), "{name:?}");
  }
  for pair in v["hosts"]["read"].as_array().unwrap() {
    let label = pair[0].as_str().unwrap();
    let read = match (pair[1].get("name"), pair[1].get("hash")) {
      (Some(name), _) => Some(HostName::Name(name.as_str().unwrap().into())),
      (_, Some(hash)) => Some(HostName::Hash(hash.as_str().unwrap().into())),
      _ => None,
    };
    assert_eq!(host_name(label), read, "{label}");
  }
}

#[test]
fn paths_and_content_types() {
  let v = vectors();
  for path in strings(&v["paths"]["valid"]) {
    assert_eq!(normalize_path(path.unwrap()), path, "{path:?}");
  }
  for path in strings(&v["paths"]["invalid"]).flatten() {
    assert_eq!(normalize_path(path), None, "{path:?}");
  }
  for pair in v["contentTypes"].as_array().unwrap() {
    let path = pair[0].as_str().unwrap();
    assert_eq!(content_type_for(path), pair[1].as_str().unwrap(), "{path}");
  }
}

#[test]
fn valid_ops() {
  for case in vectors()["ops"]["valid"].as_array().unwrap() {
    let description = &case["description"];
    let op = parse_op(&body(case), case["contentType"].as_str().unwrap())
      .unwrap_or_else(|| panic!("{description}: not an op"));
    let encoded = encode_op(&op).unwrap_or_else(|err| panic!("{description}: {err}"));
    // what the wallet tags it with (ord's tag 7): ni on every op but a name
    assert_eq!(
      op.metaprotocol().map_or(Json::Null, Json::from),
      vectors()["metaprotocol"][op.kind()],
      "{description}: metaprotocol"
    );
    match case.get("expectedJson") {
      // byte for byte what ni-protocol's encodeOp writes
      Some(json) => assert_eq!(
        std::str::from_utf8(&encoded).unwrap(),
        json.as_str().unwrap(),
        "{description}"
      ),
      None => assert_eq!(op.to_json(), case["expected"], "{description}"),
    }
    // and back through the canonical encoding
    assert_eq!(
      parse_op(&encoded, op.content_type()).as_ref(),
      Some(&op),
      "{description}"
    );
  }
}

#[test]
fn invalid_ops() {
  for case in vectors()["ops"]["invalid"].as_array().unwrap() {
    let op = parse_op(&body(case), case["contentType"].as_str().unwrap());
    assert_eq!(op, None, "{}", case["description"]);
  }
}

#[test]
fn content_encodings() {
  for case in vectors()["encodings"]["cases"].as_array().unwrap() {
    let encoding = case["encoding"].as_str().map(str::as_bytes);
    let op =
      inscription_op(&body(case), "application/json", encoding, false).map(|op| op.to_json());
    assert_eq!(
      op.as_ref(),
      case["expected"].as_object().map(|_| &case["expected"]),
      "{}",
      case["description"]
    );
  }
}

#[test]
fn a_delegate_is_never_an_op() {
  for (body, content_type) in [
    (&br#"{"p":"ni","op":"guestbook"}"#[..], "application/json"),
    (b"alice.ltc", "text/plain;charset=utf-8"),
  ] {
    assert!(inscription_op(body, content_type, None, false).is_some());
    assert_eq!(inscription_op(body, content_type, None, true), None);
    assert_eq!(inscription_op(body, "text/html", None, false), None);
  }
}

#[test]
fn icann_tlds() {
  let mut lines = ICANN_TLDS.lines();
  assert!(lines.next().unwrap().starts_with("# Version "));
  for tld in lines {
    assert_eq!(normalize_name(&format!("a.{tld}")), None, "{tld}");
  }
  for tld in ["ltc", "litecoin", "lits", "sats"] {
    assert!(normalize_name(&format!("a.{tld}")).is_some(), "{tld}");
  }
}

#[test]
fn pins() {
  for pair in vectors()["pins"].as_array().unwrap() {
    let text = pair[0].as_str().unwrap_or_default();
    assert_eq!(parse_pin(text), pin(&pair[1]), "{text:?}");
  }
}

#[test]
fn versions() {
  struct Child {
    id: String,
    height: u32,
    op: Option<Op>,
  }

  for case in vectors()["versions"].as_array().unwrap() {
    let children = case["children"]
      .as_array()
      .unwrap()
      .iter()
      .map(|child| Child {
        id: child["id"].as_str().unwrap().into(),
        height: child["height"].as_u64().unwrap().try_into().unwrap(),
        op: parse_op(
          child["body"].as_str().unwrap().as_bytes(),
          child["contentType"].as_str().unwrap(),
        ),
      })
      .collect::<Vec<Child>>();
    let versions = list_versions(&children, |child| child.op.as_ref());
    let list = versions
      .iter()
      .map(|version| serde_json::json!([version.child.id, version.number]))
      .collect::<Vec<Json>>();
    assert_eq!(Json::Array(list), case["list"], "{}", case["description"]);
    for select in case["select"].as_array().unwrap() {
      let pin = pin(&select["pin"]);
      let got = select_version(&versions, pin, |child| child.height);
      assert_eq!(
        got.as_ref().map(|v| v.child.id.as_str()),
        select["expected"].as_str(),
        "{} {pin:?}",
        case["description"]
      );
      if let Some(got) = got {
        assert_eq!(Some(got.number), select["number"].as_u64(), "{pin:?}");
      }
    }
  }
}

#[test]
fn files() {
  for case in vectors()["files"].as_array().unwrap() {
    let op = parse_op(
      case["body"].as_str().unwrap().as_bytes(),
      "application/json",
    )
    .unwrap();
    let commit = case["commitId"].as_str().unwrap();
    for pair in case["cases"].as_array().unwrap() {
      let path = pair[0].as_str().unwrap();
      assert_eq!(
        file_path(&op, commit, path).as_deref(),
        pair[1].as_str(),
        "{path:?}"
      );
    }
  }
}
