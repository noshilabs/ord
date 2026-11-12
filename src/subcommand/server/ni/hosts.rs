// Site hosts (PROTOCOL.md, Site hosts), with --sites-domain: each name's site is also served at its own host,
// <label>.<domain> (ni_protocol::site_host: `maya.ltc` is `maya-ltc`), so it has an origin of its own and nobody
// else's storage. A site host serves the site's files from /, ord's /content/ and /r/ (so recursive pages work as on
// one origin; a page opened there is sandboxed into an empty origin, SANDBOX_CSP), the mirror's /ni/api/ and ring
// links, and /.ni/frame, the frame host page for the chrome; /ni/<other name>/ there goes to that name's host, and
// nothing of the explorer is reachable. On the explorer, /ni/<name>/ redirects to the name's host. Off by default: it
// needs a domain of its own, with a wildcard certificate, apart from the explorer's and the playground's.

use {super::*, crate::index::ni::op::HostName};

/// The domain the site hosts are under, and how they are reached (https unless a URL says otherwise).
#[derive(Clone, Debug, PartialEq)]
pub struct SitesDomain {
  scheme: String,
  domain: String,
  port: Option<u16>,
}

/// Marks a request a site host passes to the gateway: its site is served there rather than redirected.
#[derive(Clone, Debug)]
pub(crate) struct OnSiteHost;

/// A site host's /content/ and /r/: whatever they serve runs in an empty origin of its own, so an inscription can't
/// read or write the site's storage. Scripts, forms, popups and dialogs still work, and fetches go out as from no
/// origin (ord answers them to any).
pub(crate) const SANDBOX_CSP: &str = "sandbox allow-scripts allow-forms allow-popups allow-modals";

/// What a page in that empty origin may load: the host's own /content/ and /r/, named in full. ord's policies say
/// `'self'` and `*:*/r/`, which a browser can't match without an origin of the page's own (WebKit blocks them).
fn recursion_csp(origin: &str) -> HeaderValue {
  HeaderValue::from_str(&format!(
    "default-src {origin}/content/ {origin}/r/ 'unsafe-eval' 'unsafe-inline' data: blob:"
  ))
  .unwrap()
}

impl SitesDomain {
  /// `example.net`, or a URL for another scheme or port (`http://localhost:8080`).
  pub fn parse(text: &str) -> Result<Self> {
    let (scheme, rest) = match text.split_once("://") {
      Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
      None => ("https".into(), text),
    };
    ensure!(
      scheme == "http" || scheme == "https",
      "--sites-domain: {scheme} is not http or https"
    );
    let rest = rest.trim_end_matches('/');
    let (domain, port) = match rest.rsplit_once(':') {
      Some((domain, port)) => (
        domain,
        Some(
          port
            .parse::<u16>()
            .map_err(|_| anyhow!("--sites-domain: {port} is not a port"))?,
        ),
      ),
      None => (rest, None),
    };
    let domain = domain.to_ascii_lowercase();
    ensure!(
      !domain.is_empty()
        && domain.split('.').all(|label| {
          !label.is_empty()
            && label
              .bytes()
              .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }),
      "--sites-domain: {domain} is not a domain"
    );
    Ok(Self {
      scheme,
      domain,
      port,
    })
  }

  /// The site host label of a request's host (lowercase, without its port), when it is one of ours.
  pub fn label<'a>(&self, host: &'a str) -> Option<&'a str> {
    host
      .strip_suffix(self.domain.as_str())?
      .strip_suffix('.')
      .filter(|label| !label.is_empty() && !label.contains('.'))
  }

  /// A site host's URL: `path` starts with `/` and may carry a query.
  pub fn url(&self, label: &str, path: &str) -> String {
    let port = self.port.map(|port| format!(":{port}")).unwrap_or_default();
    format!("{}://{label}.{}{port}{path}", self.scheme, self.domain)
  }

  /// A name's site URL, or None for anything but a name.
  pub fn name_url(&self, name: &str, path: &str) -> Option<String> {
    Some(self.url(&op::site_host(name)?, path))
  }
}

fn host(request: &http::Request<axum::body::Body>) -> Option<String> {
  let host = request.uri().host().map(str::to_owned).or_else(|| {
    request
      .headers()
      .get(header::HOST)?
      .to_str()
      .ok()
      .map(str::to_owned)
  })?;
  Some(host.split(':').next()?.to_ascii_lowercase())
}

fn text(content_type: &'static str, body: &'static str) -> Response {
  (
    StatusCode::OK,
    [
      (header::CONTENT_TYPE, content_type),
      (header::CACHE_CONTROL, "public, max-age=300"),
      (
        header::CONTENT_SECURITY_POLICY,
        "default-src 'self'; frame-src 'self'",
      ),
    ],
    body,
  )
    .into_response()
}

/// The middleware on every route: a request for a site host is the site's, anything else passes. It runs after
/// routing, so the site's own files are answered here rather than by the route the path matched.
pub(crate) async fn site_hosts(
  mut request: http::Request<axum::body::Body>,
  next: middleware::Next,
) -> Response {
  let extensions = request.extensions();
  let (Some(index), Some(settings), Some(server_config), Some(ni)) = (
    extensions.get::<Arc<Index>>().cloned(),
    extensions.get::<Arc<Settings>>().cloned(),
    extensions.get::<Arc<ServerConfig>>().cloned(),
    extensions.get::<Arc<NiServer>>().cloned(),
  ) else {
    return next.run(request).await;
  };
  let Some(sites) = &ni.sites else {
    return next.run(request).await;
  };
  let Some(label) = host(&request).and_then(|host| sites.label(&host).map(str::to_owned)) else {
    return next.run(request).await;
  };
  let path = request.uri().path().to_owned();
  // ord's recursion, sandboxed: any inscription opened there gets an empty origin of its own, never the site's
  if path.starts_with("/content/") || path.starts_with("/r/") {
    let origin = sites.url(&label, "");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.remove(header::CONTENT_SECURITY_POLICY);
    headers.append(header::CONTENT_SECURITY_POLICY, recursion_csp(&origin));
    headers.append(
      header::CONTENT_SECURITY_POLICY,
      HeaderValue::from_static(SANDBOX_CSP),
    );
    return response;
  }
  // the mirror's API and ring links, as on the mirror (no cookies, nothing of the explorer)
  if path.starts_with("/ni/api/") || path.starts_with("/ni/ring/") || path == "/ni/random" {
    return next.run(request).await;
  }
  match path.as_str() {
    "/.ni/frame" => return text("text/html;charset=utf-8", pages::FRAME_HTML),
    "/.ni/frame.js" => return text("text/javascript;charset=utf-8", pages::FRAME_JS),
    "/.ni/frame.css" => return text("text/css;charset=utf-8", pages::FRAME_CSS),
    _ => {}
  }
  let found = task::block_in_place(|| match op::host_name(&label) {
    Some(HostName::Name(name)) => Ok(Some(name)),
    Some(HostName::Hash(_)) => index.ni_hashed_host(&label),
    None => Ok(None),
  });
  let name = match found {
    Ok(Some(name)) => name,
    Ok(None) => return not_found(),
    Err(err) => return ServerError::Internal(err).into_response(),
  };
  let query = request
    .uri()
    .query()
    .map(|query| format!("?{query}"))
    .unwrap_or_default();

  // links between names: another name's site is at its own host; this one's pins are served here
  if let Some(rest) = path.strip_prefix("/ni/") {
    let (head, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let (who, pinned) = match head.split_once('@') {
      Some((who, _)) => (who, true),
      None => (head, false),
    };
    let who = urlencoding::decode(who)
      .map(Cow::into_owned)
      .unwrap_or_default();
    let other = op::normalize_name(&who);
    if other.as_deref() != Some(name.as_str()) {
      return match other.filter(|_| !pinned) {
        Some(other) => (
          StatusCode::FOUND,
          [
            (
              header::LOCATION,
              sites.name_url(&other, &format!("/{tail}{query}")).unwrap(),
            ),
            (header::CACHE_CONTROL, "no-store".into()),
          ],
        )
          .into_response(),
        None => not_found(),
      };
    }
    request.extensions_mut().insert(OnSiteHost);
    return next.run(request).await;
  }

  // the site's own files: answered as /ni/<name>/<path> on the mirror would be, here
  let Ok(uri) = format!("/ni/{name}{path}{query}").parse::<Uri>() else {
    return not_found();
  };
  let headers = request.headers().clone();
  let ask = Ask {
    index,
    settings,
    server_config,
    server: ni.clone(),
    host: Some(OnSiteHost),
    accept_encoding: AcceptEncoding(
      headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned),
    ),
    headers,
    uri,
  };
  answer(ask)
    .await
    .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn domains() {
    let sites = SitesDomain::parse("Sites.Example").unwrap();
    assert_eq!(sites.label("maya-ltc.sites.example"), Some("maya-ltc"));
    assert_eq!(sites.label("sites.example"), None);
    assert_eq!(sites.label("a.b.sites.example"), None);
    assert_eq!(sites.label("evilsites.example"), None);
    assert_eq!(
      sites.name_url("maya.ltc", "/about.html?x=1").unwrap(),
      "https://maya-ltc.sites.example/about.html?x=1"
    );
    let local = SitesDomain::parse("http://localhost:8080/").unwrap();
    assert_eq!(local.url("a-b", "/"), "http://a-b.localhost:8080/");
    assert!(SitesDomain::parse("ftp://x.org").is_err());
    assert!(SitesDomain::parse("x..org").is_err());
    assert!(SitesDomain::parse("x.org:port").is_err());
  }
}
