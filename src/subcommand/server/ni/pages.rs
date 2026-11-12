// The gateway's own pages: what a missing name or page is (what the app says on its no-site pages), a webring's list
// of sites, and the frame host page of a site host. Small, plain and early-web, with the same words as ni-indexer's
// (packages/indexer/src/pages.js); `<meta name="ni-status">` says which page it is.

use super::*;

fn escape(text: &str) -> String {
  text
    .replace('&', "&amp;")
    .replace('<', "&lt;")
    .replace('>', "&gt;")
    .replace('"', "&quot;")
    .replace('\'', "&#39;")
}

/// A page in the gateway's look: gray, centered, a title, a heading and paragraphs (already HTML).
pub(super) fn page(
  status: &str,
  title: &str,
  heading: &str,
  paragraphs: &[String],
  tip: Option<u32>,
) -> String {
  let mut html = format!(
    "<!doctype html>
<html><head><meta charset=\"utf-8\"><meta name=\"ni-status\" content=\"{status}\"><title>{}</title></head>
<body bgcolor=\"#c0c0c0\" text=\"#000000\"><center>
<h1>{}</h1>
",
    escape(title),
    escape(heading)
  );
  for paragraph in paragraphs {
    html.push_str(&format!("<p>{paragraph}</p>\n"));
  }
  let at = tip
    .map(|tip| format!(" at block {tip}"))
    .unwrap_or_default();
  html.push_str(&format!(
    "<hr width=\"300\"><font size=\"2\" face=\"Courier New\">NI gateway{at}</font>
</center></body></html>
"
  ));
  html
}

/// What /ni/<who>[@pin]/<path> would have served, and why it doesn't. `home` is the site's front page as linked
/// from here: `/ni/<who>/` on a mirror, `/` on a site host.
pub(super) fn missing(
  missing: &Missing,
  who: &str,
  pin: Pin,
  path: &str,
  home: &str,
  tip: Option<u32>,
) -> String {
  // titles and headings are text (page escapes them); paragraphs are HTML
  let home = escape(home);
  match missing {
    Missing::Free(name) => page(
      "free",
      &format!("{name} is free"),
      &format!("Nobody lives at {name} yet."),
      &[
        "It could be yours: your own name on The New Internet, with no yearly fee and a homepage that stays up."
          .into(),
        format!(
          "Claim it in The New Internet app, or with <tt>ni name register {}</tt>. Nothing is spent until you \
           confirm.",
          escape(name)
        ),
      ],
      tip,
    ),
    Missing::NoSite {
      name,
      owner,
      height,
    } => page(
      "no-site",
      &format!("{name}: under construction"),
      "Under Construction",
      &[format!(
        "{} belongs to {} since block {height}, and has no site yet.",
        escape(name),
        owner
          .as_deref()
          .map(|owner| format!("<tt>{}</tt>", escape(owner)))
          .unwrap_or_else(|| "someone".into())
      )],
      tip,
    ),
    Missing::NoVersion => page(
      "no-version",
      &format!("{who}: no such version"),
      &match pin {
        Pin::Height(height) => format!("{who} had no version at block {height}."),
        Pin::Version(version) => format!("{who} has no version {version}."),
        Pin::Head => format!("{who} has no version yet."),
      },
      &[format!("<a href=\"{home}\">See the newest version</a>.")],
      tip,
    ),
    Missing::NoFile => page(
      "no-file",
      &format!("{who}: page not found"),
      &format!("There's no page at {who}/{path}."),
      &[format!("<a href=\"{home}\">Go to the front page</a>.")],
      tip,
    ),
    Missing::NotAName => page(
      "not-a-name",
      "Not a name",
      "That isn't a name.",
      &["Names look like alice.ltc: a label, a dot and any ending.".into()],
      tip,
    ),
    Missing::Unknown => page(
      "unknown",
      "404 Not Found",
      "404 Not Found",
      &["Nothing lives at this address on The New Internet... yet.".into()],
      tip,
    ),
  }
}

/// A webring's sites, for its List link: each one that is in it, linked.
pub(super) fn ring_list(title: &str, sites: &[(String, String)], tip: Option<u32>) -> String {
  let mut items = String::from("<ol>");
  for (href, member) in sites {
    items.push_str(&format!(
      "<li><a href=\"{}\">{}</a></li>",
      escape(href),
      escape(member)
    ));
  }
  items.push_str("</ol>");
  page(
    "ring",
    &format!("{title}: the sites"),
    &format!("The {title} webring"),
    &[
      format!(
        "{} {} in this ring.",
        sites.len(),
        if sites.len() == 1 { "site" } else { "sites" }
      ),
      items,
    ],
    tip,
  )
}

/// The frame host page of a site host (/.ni/frame): the site in a same-origin frame, its path and its links to other
/// names reported to the chrome around it. Its script is /.ni/frame.js, so the page needs no inline script.
pub(super) const FRAME_HTML: &str = "<!doctype html>
<html><head><meta charset=\"utf-8\"><title>The New Internet</title><link rel=\"stylesheet\" href=\"/.ni/frame.css\">
<script src=\"/.ni/frame.js\" defer></script></head>
<body><iframe id=\"site\" src=\"/\" title=\"site\"></iframe></body></html>
";

pub(super) const FRAME_CSS: &str = "html,body,iframe{margin:0;border:0;padding:0;width:100%;height:100%;display:block;overflow:hidden}\n";

/// Reports the site's location after each load, and turns clicks on /ni/<name>/ and ni:// links into requests to go
/// there; a page's own `{ type: 'ni:sign' }` message is passed on as a request to open Sign Guestbook. The chrome
/// decides what to do with each, and may refuse it.
pub(super) const FRAME_JS: &str = "(() => {
  const frame = document.getElementById('site');
  const tell = (message) => window.parent !== window && window.parent.postMessage(message, '*');
  frame.addEventListener('load', () => {
    let doc;
    try { doc = frame.contentDocument; } catch { return; }
    if (!doc) return;
    const where = frame.contentWindow.location;
    tell({ type: 'ni:location', path: where.pathname + where.search + where.hash, title: doc.title });
    doc.addEventListener('click', (event) => {
      const link = event.target.closest && event.target.closest('a[href]');
      if (!link) return;
      const href = link.getAttribute('href');
      const match = /^ni:\\/\\/(.+)$/.exec(href) || /^\\/ni\\/([^/?#]+\\/?.*)$/.exec(href);
      if (!match) return;
      event.preventDefault();
      tell({ type: 'ni:go', to: match[1] });
    });
  });
  window.addEventListener('message', (event) => {
    if (event.source === frame.contentWindow && event.data && event.data.type === 'ni:sign') tell({ type: 'ni:sign' });
  });
})();
";
