// NI protocol v0 (docs/PROTOCOL.md in The New Internet) comes from ni-protocol (crates/ni-protocol), the same code the
// wallet uses, so ord and every client parse ops alike. This is only the bridge from ord's Inscription.

pub use ni_protocol::*;

use super::*;

/// An inscription's op: its own body, content type and content encoding as ord serves them (an inscription with a
/// delegate is not an op).
pub fn inscription_op(inscription: &Inscription) -> Option<Op> {
  let encoding = inscription.content_encoding();
  ni_protocol::inscription_op(
    inscription.body()?,
    inscription.content_type()?,
    encoding.as_ref().map(|e| e.as_bytes()),
    inscription.delegate().is_some(),
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn ord_inscriptions() {
    let op = |content_type: &str, encoding: Option<&str>, body: &[u8], delegate: bool| {
      inscription_op(&Inscription {
        content_type: Some(content_type.into()),
        content_encoding: encoding.map(Into::into),
        body: Some(body.into()),
        delegate: delegate.then(|| {
          InscriptionId {
            txid: Txid::all_zeros(),
            index: 0,
          }
          .value()
        }),
        ..default()
      })
    };
    let alice = Some(Op::Name {
      name: "alice.ltc".into(),
    });
    assert_eq!(
      op("text/plain;charset=utf-8", None, b"alice.ltc", false),
      alice
    );
    assert_eq!(op("text/plain", None, b"alice.ltc", true), None);
    assert_eq!(op("application/json", None, b"alice.ltc", false), None);
    // a brotli body, as the wallet may send one (ni-protocol's vectors.json has the rest)
    let book = hex::decode(
      "0b14807b2270223a226e69222c226f70223a226775657374626f6f6b222c2278223a2261626364656667227d03",
    )
    .unwrap();
    let guestbook = Some(Op::Guestbook {
      hide: None,
      signers: None,
    });
    assert_eq!(op("application/json", Some("br"), &book, false), guestbook);
    assert_eq!(op("application/json", Some("deflate"), &book, false), None);
  }
}
