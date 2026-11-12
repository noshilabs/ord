// An op is the inscription's own body, as ord serves it (PROTOCOL.md, Envelope): decoded if it is brotli or gzip
// encoded (any other encoding means it is not an op), at most 1 MiB once decoded, and never through a delegate.
// Decoding is strict, so every implementation stops at the same byte: one gzip member (RFC 1952, valid CRCs) or one
// brotli stream (RFC 7932, no large window), each ending where the body ends.

use {
  crate::op::{MAX_OP_BYTES, Op, is_op_type, parse_op},
  std::borrow::Cow,
};

// gzip flags (RFC 1952); the other three bits are reserved
const FHCRC: u8 = 2;
const FEXTRA: u8 = 4;
const FNAME: u8 = 8;
const FCOMMENT: u8 = 16;

fn inflate_raw(input: &[u8]) -> Option<(Vec<u8>, usize)> {
  let mut inflater = flate2::Decompress::new(false);
  let mut out = Vec::new();
  loop {
    if out.len() > MAX_OP_BYTES {
      return None;
    }
    out.reserve(64 * 1024);
    let (total_in, total_out) = (inflater.total_in(), inflater.total_out());
    let rest = input.get(usize::try_from(total_in).ok()?..)?;
    match inflater
      .decompress_vec(rest, &mut out, flate2::FlushDecompress::None)
      .ok()?
    {
      flate2::Status::StreamEnd => break,
      _ if inflater.total_in() == total_in && inflater.total_out() == total_out => return None,
      _ => {}
    }
  }
  Some((out, usize::try_from(inflater.total_in()).ok()?))
}

fn crc32(bytes: &[u8]) -> u32 {
  let mut crc = flate2::Crc::new();
  crc.update(bytes);
  crc.sum()
}

fn u16_le(bytes: &[u8], at: usize) -> Option<u16> {
  Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
  Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// One gzip member and nothing after it; the header and trailer are read here, as the reference does.
fn gunzip_one(bytes: &[u8]) -> Option<Vec<u8>> {
  if bytes.len() < 18 || bytes[..3] != [0x1f, 0x8b, 8] || bytes[3] & 0xe0 != 0 {
    return None;
  }
  let flags = bytes[3];
  let mut i = 10;
  if flags & FEXTRA != 0 {
    i += 2 + usize::from(u16_le(bytes, i)?);
  }
  for flag in [FNAME, FCOMMENT] {
    if flags & flag != 0 {
      i += bytes.get(i..)?.iter().position(|&b| b == 0)? + 1;
    }
  }
  if flags & FHCRC != 0 {
    if crc32(bytes.get(..i)?) & 0xffff != u32::from(u16_le(bytes, i)?) {
      return None;
    }
    i += 2;
  }
  let (out, used) = inflate_raw(bytes.get(i..)?)?;
  let end = i + used;
  (end + 8 == bytes.len()
    && crc32(&out) == u32_le(bytes, end)?
    && u32::try_from(out.len()).ok()? == u32_le(bytes, end + 4)?)
  .then_some(out)
}

/// One brotli stream (RFC 7932, no large window) and nothing after it.
fn unbrotli(bytes: &[u8]) -> Option<Vec<u8>> {
  use brotli_decompressor::{BrotliDecompressStream, BrotliResult, BrotliState, StandardAlloc};
  let mut state = BrotliState::new_strict(
    StandardAlloc::default(),
    StandardAlloc::default(),
    StandardAlloc::default(),
  );
  let mut out = vec![0; MAX_OP_BYTES + 1];
  let (mut available_in, mut input_offset) = (bytes.len(), 0);
  let (mut available_out, mut output_offset, mut total_out) = (out.len(), 0, 0);
  match BrotliDecompressStream(
    &mut available_in,
    &mut input_offset,
    bytes,
    &mut available_out,
    &mut output_offset,
    &mut out,
    &mut total_out,
    &mut state,
  ) {
    BrotliResult::ResultSuccess if input_offset == bytes.len() => {
      out.truncate(output_offset);
      Some(out)
    }
    _ => None,
  }
}

/// The body as ord serves it to a client that accepts `br` and `gzip`: those two are decoded, any other content
/// encoding means the inscription is not an op.
pub fn decode_body<'a>(body: &'a [u8], encoding: Option<&[u8]>) -> Option<Cow<'a, [u8]>> {
  match encoding {
    None => (body.len() <= MAX_OP_BYTES).then_some(Cow::Borrowed(body)),
    Some(b"gzip") => gunzip_one(body).map(Cow::Owned),
    Some(b"br") => unbrotli(body).map(Cow::Owned),
    Some(_) => None,
  }
}

/// An inscription's op, from its parts as ord reads them: its own body, content type and content encoding, and
/// whether it has a delegate (then it is not an op). Decoded, then parse_op.
pub fn inscription_op(
  body: &[u8],
  content_type: &str,
  content_encoding: Option<&[u8]>,
  delegate: bool,
) -> Option<Op> {
  if delegate || !is_op_type(content_type) {
    return None;
  }
  parse_op(&decode_body(body, content_encoding)?, content_type)
}
