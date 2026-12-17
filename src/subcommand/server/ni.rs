// The New Internet's gateway, with the same paths and answers as ni-indexer (packages/indexer/README.md), so the
// `ni` CLI can use ord as its indexer. The rules are in index::ni; this is only HTTP.
//
//   GET /ni/api/status | name/<name> | site/<root>[?v=n|?h=height] | ring/<ring> | owner/<address>
//   GET /ni/api/guestbook/<name or root>[?limit=&before=<sign>] | new[?limit=&before=<id or height>]
//       | rings[?limit=&before=<ring>] | site/<root>/rings | random[?not=<names or roots>] | search?q=<words>[&limit=]
//   GET /ni/<name or root>[@n|@h<height>]/<path>     /ni/<x> without the slash → 301 to /ni/<x>/
//   GET /ni/ring/<ring>/next|prev|random?from=<name or root>   302 to a member's site; /list, its sites
//   GET /ni/random                                   302 to a random site
//   GET /r/ni/name/<name>, /r/ni/site/<root>[?v=n|?h=height], /r/ni/guestbook/…   the same JSON, for inscribed pages
//
// A ring is its id or its inscription number (<ring> above).
//
// A missing name or page is a 404 that says why (ni/pages.rs). With --sites-domain each name's site has its own host
// as well (ni/hosts.rs).
//
// And the explorer's NI pages: /name/<name>, the home page's names (or --homepage), the names on address pages and
// the NI box on inscription pages. The search box sends `label.tld` to /name/.

use {
  super::*,
  crate::{
    index::ni::{self, Missing, NameInfo, NameSet, Pin, op},
    templates::{NameHtml, NiAddressHtml, NiHomeHtml, NiRolesHtml},
  },
  bitcoin::secp256k1::rand::Rng,
};

use hosts::site_hosts;

mod hosts;
mod pages;

/// How many new names the home page lists.
const HOME_NAMES: usize = 12;
/// Entries of a list answer by default and at most: guestbooks, the feed, the rings; and search hits of each kind.
const LIMIT: usize = 100;
const MAX_LIMIT: usize = 1000;
const SEARCH_LIMIT: usize = 20;
const MAX_SEARCH_LIMIT: usize = 100;
/// The names and roots /ni/api/random?not= may leave out.
const MAX_NOT: usize = 100;

/// What the gateway needs besides the index: the site hosts' domain.
pub(crate) struct NiServer {
  pub(crate) sites: Option<hosts::SitesDomain>,
}

impl NiServer {
  pub(crate) fn new(sites_domain: Option<&str>) -> Result<Self> {
    Ok(Self {
      sites: sites_domain.map(hosts::SitesDomain::parse).transpose()?,
    })
  }
}

static CONTENT_SOURCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\S+)/content/").unwrap());

/// A site host's pages may load anything from their own origin, and nothing from any other.
const SITE_HOST_CSP: &str = "default-src 'self' 'unsafe-eval' 'unsafe-inline' data: blob:";

/// ord's stylesheet with NI's look after it (static/ni.css), so `static/index.css` stays upstream's file.
async fn stylesheet() -> ServerResult {
  let css = ["index.css", "ni.css"]
    .iter()
    .map(|file| StaticAssets::get(file).unwrap().data)
    .collect::<Vec<Cow<[u8]>>>()
    .concat();
  Ok(([(header::CONTENT_TYPE, "text/css")], css).into_response())
}

/// With NI indexed, the server's router with NI's routes and look, and the site hosts with --sites-domain; without,
/// the router as it came.
pub(super) fn layer(
  router: Router<Arc<ServerConfig>>,
  index: &Index,
  sites_domain: Option<&str>,
) -> Result<Router<Arc<ServerConfig>>> {
  if index.ni().is_none() {
    ensure!(
      sites_domain.is_none(),
      "--sites-domain serves NI sites: it needs an index built with --index-ni"
    );
    return Ok(router);
  }
  let server = Arc::new(NiServer::new(sites_domain)?);
  let router = router.merge(routes());
  let router = match server.sites {
    Some(_) => router.layer(middleware::from_fn(site_hosts)),
    None => router,
  };
  Ok(router.layer(Extension(server)))
}

fn routes() -> Router<Arc<ServerConfig>> {
  Router::new()
    .route("/static/index.css", get(stylesheet))
    .route("/ni", get(gateway))
    .route("/ni/", get(gateway))
    .route("/ni/{*path}", get(gateway))
    .route("/r/ni/name/{name}", get(r_name))
    .route("/r/ni/site/{root}", get(r_site))
    .route("/r/ni/guestbook/{site}", get(r_guestbook))
    .route("/name/{name}", get(name))
}

fn json(status: StatusCode, body: impl Serialize) -> Response {
  (
    status,
    [
      (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
      (
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
      ),
    ],
    Json(body),
  )
    .into_response()
}

fn api_error(status: StatusCode, error: &str) -> Response {
  json(status, serde_json::json!({ "error": error }))
}

fn html(status: StatusCode, body: String) -> Response {
  (
    status,
    [
      (header::CONTENT_TYPE, "text/html;charset=utf-8"),
      (header::CACHE_CONTROL, "no-store"),
    ],
    body,
  )
    .into_response()
}

fn not_found() -> Response {
  html(
    StatusCode::NOT_FOUND,
    pages::missing(&Missing::Unknown, "", Pin::Head, "", "/", None),
  )
}

fn tip(index: &Index) -> Option<u32> {
  index.block_height().ok().flatten().map(|height| height.n())
}

/// The 404 page for /ni/<who>[@pin]/<path>: what the name or site is, and why it has nothing there.
fn missing(index: &Index, who: &str, pin: Pin, path: &str, home: &str) -> ServerResult {
  let why = index.ni_missing(who, pin)?;
  Ok(html(
    StatusCode::NOT_FOUND,
    pages::missing(&why, who, pin, path, home, tip(index)),
  ))
}

fn redirect(location: &str) -> Response {
  (
    StatusCode::FOUND,
    [
      (header::LOCATION, location.to_owned()),
      (header::CACHE_CONTROL, "no-store".to_owned()),
    ],
  )
    .into_response()
}

/// A query's parameters, decoded.
fn query_params(query: Option<&str>) -> Vec<(String, String)> {
  query
    .unwrap_or_default()
    .split('&')
    .filter(|pair| !pair.is_empty())
    .map(|pair| {
      let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
      let decode = |text: &str| {
        urlencoding::decode(&text.replace('+', " "))
          .map(Cow::into_owned)
          .unwrap_or_default()
      };
      (decode(key), decode(value))
    })
    .collect()
}

fn param<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
  params
    .iter()
    .find(|(k, _)| k == key)
    .map(|(_, value)| value.as_str())
}

/// ?limit= between 1 and `max`, `default` without one; None when malformed.
fn limit(params: &[(String, String)], default: usize, max: usize) -> Option<usize> {
  match param(params, "limit") {
    None => Some(default),
    Some(text) => text
      .parse::<usize>()
      .ok()
      .filter(|limit| (1..=max).contains(limit)),
  }
}

/// Where a member of a ring lives: its site host when there is one, else its address on this mirror.
fn member_url(server: &NiServer, member: &str) -> String {
  server
    .sites
    .as_ref()
    .and_then(|sites| sites.name_url(member, "/"))
    .unwrap_or_else(|| format!("/ni/{member}/"))
}

/// ?v=n or ?h=height for the site API: Head without one, None when malformed.
fn query_pin(query: Option<&str>) -> Option<Pin> {
  let params = query
    .unwrap_or_default()
    .split('&')
    .filter_map(|pair| pair.split_once('=').or(Some((pair, ""))))
    .map(|(key, value)| {
      let value = value.replace('+', " ");
      (
        key.to_owned(),
        urlencoding::decode(&value).map(Cow::into_owned).ok(),
      )
    })
    .collect::<Vec<(String, Option<String>)>>();
  for key in ["v", "h"] {
    if let Some((_, value)) = params.iter().find(|(k, _)| k == key) {
      let pin = ni::op::parse_pin(&format!("?{key}={}", value.as_deref()?));
      return (pin != Pin::Head).then_some(pin);
    }
  }
  Some(Pin::Head)
}

/// ord's CSP lets a page load /content/ and /r/ only; pages served here load their own files from /ni/.
fn widen_csp(value: &HeaderValue) -> HeaderValue {
  let value = String::from_utf8_lossy(value.as_bytes());
  HeaderValue::from_str(&CONTENT_SOURCE.replace_all(&value, "$1/content/ $1/ni/")).unwrap()
}

enum Gateway {
  Done(Response),
  File(ni::NiFile),
  /// the browser has this file already (If-None-Match)
  Unchanged(ni::NiFile),
}

/// A request to the gateway, with what answering it takes.
struct Ask {
  index: Arc<Index>,
  settings: Arc<Settings>,
  server_config: Arc<ServerConfig>,
  server: Arc<NiServer>,
  /// on a site host: the site's name
  host: Option<hosts::OnSiteHost>,
  accept_encoding: AcceptEncoding,
  headers: HeaderMap,
  uri: Uri,
}

async fn gateway(
  Extension(index): Extension<Arc<Index>>,
  Extension(settings): Extension<Arc<Settings>>,
  Extension(server_config): Extension<Arc<ServerConfig>>,
  Extension(server): Extension<Arc<NiServer>>,
  host: Option<Extension<hosts::OnSiteHost>>,
  accept_encoding: AcceptEncoding,
  headers: HeaderMap,
  uri: Uri,
) -> ServerResult {
  answer(Ask {
    index,
    settings,
    server_config,
    server,
    host: host.map(|Extension(host)| host),
    accept_encoding,
    headers,
    uri,
  })
  .await
}

async fn answer(ask: Ask) -> ServerResult {
  let Ask {
    index,
    settings,
    server_config,
    server,
    host,
    accept_encoding,
    headers,
    uri,
  } = ask;
  match task::block_in_place(|| {
    route(
      &index,
      &server_config,
      &server,
      host.as_ref(),
      &headers,
      &uri,
    )
  })? {
    Gateway::Done(response) => Ok(response),
    Gateway::Unchanged(file) => Ok(
      (
        StatusCode::NOT_MODIFIED,
        [
          (header::ETAG, etag(&file)),
          (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
        ],
      )
        .into_response(),
    ),
    Gateway::File(file) => {
      serve(
        &index,
        &settings,
        &server_config,
        file,
        accept_encoding,
        host.is_some(),
      )
      .await
    }
  }
}

/// --homepage: the inscription's content at /, served as the gateway serves a site's files.
pub(super) async fn homepage(
  index: &Index,
  settings: &Settings,
  server_config: &ServerConfig,
  id: InscriptionId,
  accept_encoding: AcceptEncoding,
) -> ServerResult {
  let file = ni::NiFile {
    id,
    immutable: false,
  };
  serve(index, settings, server_config, file, accept_encoding, false).await
}

/// A file as ord's /content serves it, with the gateway's CSP: ord's, widened to the mirror's /ni/; on a site host,
/// only its own origin's (which serves /content/ and /r/ too).
async fn serve(
  index: &Index,
  settings: &Settings,
  server_config: &ServerConfig,
  file: ni::NiFile,
  accept_encoding: AcceptEncoding,
  on_site_host: bool,
) -> ServerResult {
  let content = match r::content_inner(
    index,
    settings,
    server_config,
    file.id,
    accept_encoding,
    true,
  )
  .await
  {
    Ok(response) => response,
    Err(ServerError::NotFound(_)) if server_config.proxy.is_some() => task::block_in_place(|| {
      Server::proxy(
        server_config.proxy.as_ref().unwrap(),
        &format!("/content/{}", file.id),
      )
    })?,
    Err(err) => err.into_response(),
  };

  let (mut parts, body) = content.into_parts();
  let csp = if on_site_host {
    vec![HeaderValue::from_static(SITE_HOST_CSP)]
  } else {
    parts
      .headers
      .get_all(header::CONTENT_SECURITY_POLICY)
      .iter()
      .map(widen_csp)
      .collect::<Vec<HeaderValue>>()
  };
  parts.headers.remove(header::CONTENT_SECURITY_POLICY);
  for value in csp {
    parts.headers.append(header::CONTENT_SECURITY_POLICY, value);
  }
  parts
    .headers
    .insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
  // a URL that may serve another file later is revalidated by ETag instead of inheriting "immutable"
  if parts.status == StatusCode::OK && !file.immutable {
    parts
      .headers
      .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    parts.headers.insert(header::ETAG, etag(&file));
  }
  Ok(Response::from_parts(parts, body))
}

fn etag(file: &ni::NiFile) -> HeaderValue {
  HeaderValue::from_str(&format!("W/\"{}\"", file.id)).unwrap()
}

fn route(
  index: &Index,
  server_config: &ServerConfig,
  server: &NiServer,
  host: Option<&hosts::OnSiteHost>,
  headers: &HeaderMap,
  uri: &Uri,
) -> ServerResult<Gateway> {
  let parts = uri.path().split('/').skip(1).collect::<Vec<&str>>();
  if parts.len() < 2 || parts[1].is_empty() {
    return Ok(Gateway::Done(not_found()));
  }
  if parts[1] == "api" {
    let arg = (parts.len() > 3).then(|| {
      urlencoding::decode(&parts[3..].join("/"))
        .map(Cow::into_owned)
        .unwrap_or_default()
    });
    return api(
      index,
      server_config,
      parts.get(2).copied(),
      arg.as_deref(),
      uri.query(),
    )
    .map(Gateway::Done);
  }
  // `ring` and `random` are not names (a name has a dot)
  if parts[1] == "ring" {
    return ring_link(index, server, &parts[2..], uri.query()).map(Gateway::Done);
  }
  if parts[1] == "random" && parts.len() == 2 {
    return random_site(index, server, uri.query()).map(Gateway::Done);
  }

  let head = parts[1];
  let (who, pin) = match head.find('@') {
    None => (head, Pin::Head),
    Some(at) => {
      let pin = ni::op::parse_pin(&head[at..]);
      if pin == Pin::Head {
        return Ok(Gateway::Done(not_found()));
      }
      (&head[..at], pin)
    }
  };
  let Ok(who) = urlencoding::decode(who) else {
    return Ok(Gateway::Done(not_found()));
  };
  if parts.len() == 2 {
    let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    return Ok(Gateway::Done(
      (
        StatusCode::MOVED_PERMANENTLY,
        [(header::LOCATION, format!("/ni/{head}/{query}"))],
      )
        .into_response(),
    ));
  }
  // paths are kept to characters that need no escaping, so the raw path is the tree's path
  let path = parts[2..].join("/");
  // with site hosts, a name's newest version lives at its own host
  if host.is_none()
    && pin == Pin::Head
    && let Some(sites) = &server.sites
    && let Some(name) = op::normalize_name(&who)
  {
    let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    return Ok(Gateway::Done(redirect(
      &sites.name_url(&name, &format!("/{path}{query}")).unwrap(),
    )));
  }
  let Some(file) = index.ni_file(&who, pin, &path)? else {
    let home = match host {
      Some(_) => "/".into(),
      None => format!("/ni/{who}/"),
    };
    return missing(index, &who, pin, &path, &home).map(Gateway::Done);
  };
  if !file.immutable && headers.get(header::IF_NONE_MATCH) == Some(&etag(&file)) {
    return Ok(Gateway::Unchanged(file));
  }
  Ok(Gateway::File(file))
}

/// /ni/ring/<ring>/next|prev|random?from=<name or root>: a 302 to the member after `from`, before it, or any other
/// (the first or last without `from`), as webring.org's CGI did, so ring bars work in any browser; /list, the ring's
/// sites. Members are the sites in the ring: it lists them, and their newest version lists it.
fn ring_link(
  index: &Index,
  server: &NiServer,
  parts: &[&str],
  query: Option<&str>,
) -> ServerResult {
  let [ring, which] = parts else {
    return Ok(not_found());
  };
  let ring = urlencoding::decode(ring)
    .map(Cow::into_owned)
    .unwrap_or_default();
  let Some((info, live)) = index.ni_ring_live(&ring)? else {
    return Ok(html(
      StatusCode::NOT_FOUND,
      pages::page(
        "unknown",
        "No such webring",
        "No such webring",
        &["There's no webring with that id or number here.".into()],
        tip(index),
      ),
    ));
  };
  if live.is_empty() {
    return Ok(html(
      StatusCode::NOT_FOUND,
      pages::page(
        "ring",
        &info.title,
        &format!("The {} webring has no sites yet.", info.title),
        &["A site joins by listing the ring in its newest version, once the ring lists it.".into()],
        tip(index),
      ),
    ));
  }
  let params = query_params(query);
  let at = match param(&params, "from") {
    Some(from) => index.ni_ring_position(&live, from)?,
    None => None,
  };
  let n = live.len();
  let pick = match *which {
    "next" => at.map_or(0, |i| (i + 1) % n),
    "prev" => at.map_or(n - 1, |i| (i + n - 1) % n),
    "random" => match at {
      Some(i) if n > 1 => {
        let pick = bitcoin::secp256k1::rand::thread_rng().gen_range(0..n - 1);
        if pick >= i { pick + 1 } else { pick }
      }
      _ => bitcoin::secp256k1::rand::thread_rng().gen_range(0..n),
    },
    "list" => {
      let sites = live
        .iter()
        .map(|site| (member_url(server, &site.member), site.member.clone()))
        .collect::<Vec<(String, String)>>();
      return Ok(html(
        StatusCode::OK,
        pages::ring_list(&info.title, &sites, tip(index)),
      ));
    }
    _ => return Ok(not_found()),
  };
  Ok(redirect(&member_url(server, &live[pick].member)))
}

/// /ni/random[?not=<names or roots>]: a 302 to a random site that has a version and a name.
fn random_site(index: &Index, server: &NiServer, query: Option<&str>) -> ServerResult {
  let params = query_params(query);
  let not = param(&params, "not")
    .unwrap_or_default()
    .split(',')
    .filter(|text| !text.is_empty())
    .take(MAX_NOT)
    .collect::<Vec<&str>>();
  Ok(match index.ni_random(&not)? {
    Some(site) => redirect(&member_url(server, &site.name)),
    None => html(
      StatusCode::NOT_FOUND,
      pages::page(
        "unknown",
        "Nowhere to go yet",
        "Nowhere to go yet",
        &["No site here has a name and a version yet.".into()],
        tip(index),
      ),
    ),
  })
}

const NI_OFF: &str = "NI is off on this server";

fn api(
  index: &Index,
  server_config: &ServerConfig,
  route: Option<&str>,
  raw_arg: Option<&str>,
  query: Option<&str>,
) -> ServerResult {
  let arg = raw_arg.filter(|arg| !arg.is_empty());
  let params = query_params(query);
  Ok(match route {
    Some("status") if raw_arg.is_none() => match index.ni_status()? {
      Some(status) => json(StatusCode::OK, status),
      None => api_error(StatusCode::NOT_FOUND, NI_OFF),
    },
    Some("name") => match arg.map(|arg| index.ni_name(arg)).transpose()?.flatten() {
      Some(name) => json(StatusCode::OK, name),
      None => api_error(StatusCode::NOT_FOUND, "name not registered"),
    },
    Some("guestbook") => return guestbook_api(index, arg, query),
    Some("new") if raw_arg.is_none() => {
      let Some(limit) = limit(&params, LIMIT, MAX_LIMIT) else {
        return Ok(api_error(StatusCode::BAD_REQUEST, "limit is 1 to 1000"));
      };
      match index.ni_feed(param(&params, "before"), limit)? {
        None => api_error(StatusCode::NOT_FOUND, NI_OFF),
        Some(Err(ni::BadCursor)) => api_error(
          StatusCode::BAD_REQUEST,
          "before is an item's id or a height",
        ),
        Some(Ok(feed)) => json(StatusCode::OK, feed),
      }
    }
    Some("files") if arg == Some("types") => match index.ni_file_types()? {
      Some(types) => json(StatusCode::OK, types),
      None => api_error(StatusCode::NOT_FOUND, NI_OFF),
    },
    Some("files") if raw_arg.is_none() => {
      let Some(types) = ni::FileTypes::parse(param(&params, "type")) else {
        return Ok(api_error(
          StatusCode::BAD_REQUEST,
          "type is a kind (image, code, program) or a media type (image/gif)",
        ));
      };
      let Some(limit) = limit(&params, LIMIT, MAX_LIMIT) else {
        return Ok(api_error(StatusCode::BAD_REQUEST, "limit is 1 to 1000"));
      };
      match index.ni_files(&types, param(&params, "before"), limit)? {
        None => api_error(StatusCode::NOT_FOUND, NI_OFF),
        Some(Err(ni::BadCursor)) => api_error(StatusCode::BAD_REQUEST, "before is a file's id"),
        Some(Ok(files)) => json(StatusCode::OK, files),
      }
    }
    Some("names") if raw_arg.is_none() => {
      let Some(limit) = limit(&params, LIMIT, MAX_LIMIT) else {
        return Ok(api_error(StatusCode::BAD_REQUEST, "limit is 1 to 1000"));
      };
      match index.ni_names(param(&params, "before"), limit)? {
        None => api_error(StatusCode::NOT_FOUND, NI_OFF),
        Some(Err(ni::BadCursor)) => {
          api_error(StatusCode::BAD_REQUEST, "before is a registration's id")
        }
        Some(Ok(names)) => json(StatusCode::OK, names),
      }
    }
    // LTC-20, as ord20-indexer counts it (index/ni/ltc20.rs): the tokens newest first, one token, an address's
    Some("ltc20") if raw_arg.is_none() => {
      let Some(limit) = limit(&params, LIMIT, MAX_LIMIT) else {
        return Ok(api_error(StatusCode::BAD_REQUEST, "limit is 1 to 1000"));
      };
      match index.ni_ltc20_tokens(param(&params, "before"), limit)? {
        None => api_error(StatusCode::NOT_FOUND, NI_OFF),
        Some(Err(ni::BadCursor)) => api_error(StatusCode::BAD_REQUEST, "before is a token's tick"),
        Some(Ok(tokens)) => json(StatusCode::OK, tokens),
      }
    }
    Some("ltc20") => match arg.map(|tick| index.ni_ltc20(tick)).transpose()?.flatten() {
      Some(token) => json(StatusCode::OK, token),
      None => api_error(StatusCode::NOT_FOUND, "no such token"),
    },
    // a valid transfer inscription not yet sent, by the output it was made on; an address's, by the address
    Some("ltc20-transfer") => match arg.and_then(|outpoint| outpoint.parse::<OutPoint>().ok()) {
      None => api_error(
        StatusCode::BAD_REQUEST,
        "an outpoint is needed, as txid:vout",
      ),
      Some(outpoint) => match index.ni_ltc20_transfer(outpoint)? {
        None => api_error(StatusCode::NOT_FOUND, NI_OFF),
        Some(None) => api_error(StatusCode::NOT_FOUND, "no transfer waiting there"),
        Some(Some(transfer)) => json(StatusCode::OK, transfer),
      },
    },
    Some("ltc20-transfers") => match arg {
      None => api_error(StatusCode::BAD_REQUEST, "an address is needed"),
      Some(address) => {
        let Some(limit) = limit(&params, LIMIT, MAX_LIMIT) else {
          return Ok(api_error(StatusCode::BAD_REQUEST, "limit is 1 to 1000"));
        };
        match index.ni_ltc20_transfers(address, limit)? {
          None => api_error(StatusCode::NOT_FOUND, NI_OFF),
          Some(transfers) => json(StatusCode::OK, transfers),
        }
      }
    },
    Some("ltc20-balances") => match arg {
      None => api_error(StatusCode::BAD_REQUEST, "an address is needed"),
      Some(address) => match index.ni_ltc20_balances(address)? {
        None => api_error(StatusCode::NOT_FOUND, NI_OFF),
        Some(balances) => json(StatusCode::OK, balances),
      },
    },
    Some("rings") if raw_arg.is_none() => {
      let Some(limit) = limit(&params, LIMIT, MAX_LIMIT) else {
        return Ok(api_error(StatusCode::BAD_REQUEST, "limit is 1 to 1000"));
      };
      match index.ni_rings(param(&params, "before"), limit)? {
        None => api_error(StatusCode::NOT_FOUND, NI_OFF),
        Some(Err(ni::BadCursor)) => {
          api_error(StatusCode::BAD_REQUEST, "before is a ring's id or number")
        }
        Some(Ok(rings)) => json(StatusCode::OK, rings),
      }
    }
    Some("random") if raw_arg.is_none() => {
      let not = param(&params, "not")
        .unwrap_or_default()
        .split(',')
        .filter(|text| !text.is_empty())
        .take(MAX_NOT)
        .collect::<Vec<&str>>();
      match index.ni_random(&not)? {
        Some(site) => json(StatusCode::OK, site),
        None => api_error(StatusCode::NOT_FOUND, "no site to visit yet"),
      }
    }
    Some("search") if raw_arg.is_none() => {
      let Some(q) = param(&params, "q").and_then(ni::search_words) else {
        return Ok(api_error(
          StatusCode::BAD_REQUEST,
          "q is 1 to 64 characters",
        ));
      };
      let Some(limit) = limit(&params, SEARCH_LIMIT, MAX_SEARCH_LIMIT) else {
        return Ok(api_error(StatusCode::BAD_REQUEST, "limit is 1 to 100"));
      };
      match index.ni_search(&q, limit)? {
        Some(search) => json(StatusCode::OK, search),
        None => api_error(StatusCode::NOT_FOUND, NI_OFF),
      }
    }
    Some("site") if arg.is_some_and(|arg| arg.ends_with("/rings")) => {
      match index.ni_site_rings(arg.unwrap().strip_suffix("/rings").unwrap())? {
        Some(rings) => json(StatusCode::OK, rings),
        None => api_error(StatusCode::NOT_FOUND, "no site with that root"),
      }
    }
    Some("site") => {
      let Some(pin) = query_pin(query) else {
        return Ok(api_error(
          StatusCode::BAD_REQUEST,
          "bad pin: use ?v=<n> or ?h=<height>, from 1",
        ));
      };
      match arg
        .map(|arg| index.ni_site(arg, pin))
        .transpose()?
        .flatten()
      {
        None => api_error(StatusCode::NOT_FOUND, "no site with that root"),
        Some(site) if site.version.is_none() => api_error(StatusCode::NOT_FOUND, "no such version"),
        Some(site) => json(StatusCode::OK, site),
      }
    }
    Some("ring") => match arg.map(|arg| index.ni_ring(arg)).transpose()?.flatten() {
      Some(ring) => json(StatusCode::OK, ring),
      None => api_error(StatusCode::NOT_FOUND, "no ring with that id or number"),
    },
    Some("owner") => {
      let Some(arg) = arg else {
        return Ok(api_error(StatusCode::NOT_FOUND, "unknown address"));
      };
      let Ok(address) = arg
        .parse::<Address<NetworkUnchecked>>()
        .map_err(|err| err.to_string())
        .and_then(|address| {
          address
            .require_network(server_config.chain.network())
            .map_err(|err| err.to_string())
        })
      else {
        return Ok(api_error(StatusCode::BAD_REQUEST, "not an address"));
      };
      match index.ni_holdings(&address)? {
        Some(info) => json(StatusCode::OK, info),
        None => api_error(StatusCode::NOT_FOUND, "unknown address"),
      }
    }
    _ => api_error(StatusCode::NOT_FOUND, "not found"),
  })
}

/// GET /ni/api/guestbook/<name or root>[?limit=&before=<sign id>], and /r/ni/guestbook/… for inscribed pages.
fn guestbook_api(index: &Index, arg: Option<&str>, query: Option<&str>) -> ServerResult {
  let params = query_params(query);
  let Some(limit) = limit(&params, LIMIT, MAX_LIMIT) else {
    return Ok(api_error(StatusCode::BAD_REQUEST, "limit is 1 to 1000"));
  };
  Ok(
    match arg
      .map(|arg| index.ni_guestbook(arg, limit, param(&params, "before")))
      .transpose()?
      .flatten()
    {
      None => api_error(StatusCode::NOT_FOUND, "no site with that name or root"),
      Some(Err(ni::BadCursor)) => api_error(
        StatusCode::BAD_REQUEST,
        "before is not a sign in this guestbook",
      ),
      Some(Ok(guestbook)) => json(StatusCode::OK, guestbook),
    },
  )
}

async fn r_guestbook(
  Extension(index): Extension<Arc<Index>>,
  Path(site): Path<String>,
  uri: Uri,
) -> ServerResult {
  task::block_in_place(|| guestbook_api(&index, Some(&site), uri.query()))
}

async fn r_name(Extension(index): Extension<Arc<Index>>, Path(name): Path<String>) -> ServerResult {
  task::block_in_place(|| {
    Ok(
      Json(
        index
          .ni_name(&name)?
          .ok_or_not_found(|| format!("name {name}"))?,
      )
      .into_response(),
    )
  })
}

async fn r_site(
  Extension(index): Extension<Arc<Index>>,
  Path(root): Path<String>,
  uri: Uri,
) -> ServerResult {
  task::block_in_place(|| {
    let pin = query_pin(uri.query()).ok_or_else(|| {
      ServerError::BadRequest("bad pin: use ?v=<n> or ?h=<height>, from 1".into())
    })?;
    let site = index
      .ni_site(&root, pin)?
      .ok_or_not_found(|| format!("site {root}"))?;
    if site.version.is_none() {
      return Err(ServerError::NotFound(format!(
        "site {root} version not found"
      )));
    }
    Ok(Json(site).into_response())
  })
}

/// The search box's name: `label.tld` that isn't also a sat (decimal notation is `block.offset`).
pub(super) fn search_name(index: &Index, query: &str) -> Option<String> {
  index.ni()?;
  ni::op::normalize_name(query).filter(|_| query.parse::<Sat>().is_err())
}

/// The home page: with NI, name search and the newest names beside ord's latest inscriptions.
pub(super) fn home(
  index: &Index,
  server_config: Arc<ServerConfig>,
  home: HomeHtml,
) -> ServerResult {
  if index.ni().is_none() {
    return Ok(home.page(server_config).into_response());
  }
  let names = index.ni_newest_names(HOME_NAMES)?;
  Ok(
    NiHomeHtml { names, home }
      .page(server_config)
      .into_response(),
  )
}

/// The address page: with NI, with the names the address holds.
pub(super) fn address(
  index: &Index,
  server_config: Arc<ServerConfig>,
  mut address: AddressHtml,
) -> ServerResult {
  if index.ni().is_none() {
    return Ok(address.page(server_config).into_response());
  }
  let names = index
    .ni_holdings(&address.address)?
    .map(|holdings| holdings.names)
    .unwrap_or_default();
  address.header = false;
  Ok(
    NiAddressHtml { names, address }
      .page(server_config)
      .into_response(),
  )
}

/// The NI box of an inscription page.
pub(super) fn roles(
  index: &Index,
  id: InscriptionId,
  inscription: &Inscription,
) -> ServerResult<NiRolesHtml> {
  Ok(NiRolesHtml {
    id,
    roles: index.ni_roles(id, inscription)?,
  })
}

#[derive(Serialize)]
struct NameJson<'a> {
  status: &'static str,
  #[serde(flatten)]
  info: &'a NameInfo,
  history: &'a [NameSet],
}

/// GET /name/<name>: status, registration, owner, where it points, records and the history of its sets. An
/// unregistered name is a 404 that says it's available.
async fn name(
  Extension(server_config): Extension<Arc<ServerConfig>>,
  Extension(index): Extension<Arc<Index>>,
  AcceptJson(accept_json): AcceptJson,
  Path(text): Path<String>,
) -> ServerResult {
  task::block_in_place(|| {
    let name = ni::op::normalize_name(&text).ok_or_else(|| {
      ServerError::BadRequest(format!("{text} is not a name: names are label.tld"))
    })?;
    if name != text {
      return Ok(Redirect::to(&format!("/name/{name}")).into_response());
    }
    if index.ni().is_none() {
      return Err(ServerError::NotFound("names are off on this server".into()));
    }
    let info = index.ni_name(&name)?;
    let history = match &info {
      Some(info) => index.ni_name_history(info)?,
      None => Vec::new(),
    };
    let status = if info.is_some() {
      StatusCode::OK
    } else {
      StatusCode::NOT_FOUND
    };

    if accept_json {
      return Ok(match &info {
        Some(info) => (
          status,
          Json(NameJson {
            status: "registered",
            info,
            history: &history,
          }),
        )
          .into_response(),
        None => (
          status,
          Json(serde_json::json!({ "name": name, "status": "available" })),
        )
          .into_response(),
      });
    }

    let versions = match info.as_ref().and_then(|info| info.set.as_ref()) {
      Some(set) => index
        .ni_site(&set.site, Pin::Head)?
        .map(|site| site.versions.len())
        .unwrap_or_default(),
      None => 0,
    };
    Ok(
      (
        status,
        NameHtml {
          name,
          info,
          history,
          versions,
        }
        .page(server_config),
      )
        .into_response(),
    )
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn csp_gets_ni_beside_content() {
    assert_eq!(
      widen_csp(&HeaderValue::from_static(
        "default-src https://*:*/content/ https://*:*/blockheight https://*:*/r/ http://*:*/content/ http://*:*/blockheight http://*:*/r/ 'unsafe-eval'"
      )),
      "default-src https://*:*/content/ https://*:*/ni/ https://*:*/blockheight https://*:*/r/ http://*:*/content/ http://*:*/ni/ http://*:*/blockheight http://*:*/r/ 'unsafe-eval'"
    );
    assert_eq!(
      widen_csp(&HeaderValue::from_static("default-src 'self' data:")),
      "default-src 'self' data:"
    );
  }

  #[test]
  fn query_pins() {
    assert_eq!(query_pin(None), Some(Pin::Head));
    assert_eq!(query_pin(Some("x=1")), Some(Pin::Head));
    assert_eq!(query_pin(Some("v=2")), Some(Pin::Version(2)));
    assert_eq!(query_pin(Some("h=%31%30")), Some(Pin::Height(10)));
    assert_eq!(query_pin(Some("h=5&v=2")), Some(Pin::Version(2)));
    assert_eq!(query_pin(Some("v=0")), None);
    assert_eq!(query_pin(Some("v=")), None);
    assert_eq!(query_pin(Some("v")), None);
  }
}
