// Explorer pages for The New Internet: a name's page, the NI box on inscription pages, and the names on the home and
// address pages. The home and address pages wrap ord's own templates, which stay unchanged.

use {
  super::*,
  crate::index::ni::{Change, NameBrief, NameInfo, NameSet, Outcome, OwnedName, Role},
};

/// GET /name/<name>: a registered name, or an available one (`info` None).
#[derive(Boilerplate)]
pub(crate) struct NameHtml {
  pub(crate) name: String,
  pub(crate) info: Option<NameInfo>,
  pub(crate) history: Vec<NameSet>,
  /// the number of versions of the site the name points to, when it is a site root
  pub(crate) versions: usize,
}

impl PageContent for NameHtml {
  fn title(&self) -> String {
    self.name.clone()
  }
}

impl NameHtml {
  fn status(&self) -> String {
    match &self.info {
      None => "available".into(),
      Some(_) => "registered".into(),
    }
  }
}

/// The NI box on an inscription page.
#[derive(Boilerplate, Default)]
pub struct NiRolesHtml {
  pub(crate) id: InscriptionId,
  pub(crate) roles: Vec<Role>,
}

impl NiRolesHtml {
  fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
  }

  fn changes(changes: &[Change]) -> String {
    changes
      .iter()
      .map(|change| match change {
        Change::Added(path) => format!("+{path}"),
        Change::Changed(path) => format!("~{path}"),
        Change::Removed(path) => format!("-{path}"),
      })
      .collect::<Vec<String>>()
      .join(" ")
  }
}

/// The home page with NI: name search and the newest names, then ord's home.
#[derive(Boilerplate)]
pub(crate) struct NiHomeHtml {
  pub(crate) names: Vec<NameBrief>,
  pub(crate) home: HomeHtml,
}

impl PageContent for NiHomeHtml {
  fn title(&self) -> String {
    self.home.title()
  }
}

/// The address page: the names the address holds, then ord's address page (`header` false).
#[derive(Boilerplate)]
pub(crate) struct NiAddressHtml {
  pub(crate) names: Vec<OwnedName>,
  pub(crate) address: AddressHtml,
}

impl PageContent for NiAddressHtml {
  fn title(&self) -> String {
    self.address.title()
  }
}

#[cfg(test)]
mod tests {
  use {super::*, crate::index::ni::Brief};

  fn brief(n: u32) -> Brief {
    Brief {
      id: inscription_id(n),
      number: n.try_into().unwrap(),
      height: n * 10,
    }
  }

  #[test]
  fn available_name() {
    assert_regex_match!(
      NameHtml {
        name: "alice.ltc".into(),
        info: None,
        history: Vec::new(),
        versions: 0,
      },
      ".*<h1>alice.ltc</h1>.*<dd>available</dd>.*ni name register alice.ltc.*"
    );
  }

  #[test]
  fn roles() {
    let html = NiRolesHtml {
      id: inscription_id(1),
      roles: vec![
        Role::Registration {
          name: "alice.ltc".into(),
          outcome: Outcome::Won,
        },
        Role::Registration {
          name: "bob.ltc".into(),
          outcome: Outcome::Lost(brief(2)),
        },
        Role::Version {
          root: brief(3),
          number: 2,
          message: Some("<b>hi</b>".into()),
          changes: vec![
            Change::Added("a.html".into()),
            Change::Changed("index.html".into()),
            Change::Removed("old.html".into()),
          ],
        },
        Role::Site { versions: 4 },
      ],
    }
    .to_string();
    assert_regex_match!(
      html,
      "<ul class=ni>
  <li>Name registration: <a href=/name/alice.ltc>alice.ltc</a>,
    the first, so it holds the name</li>
  <li>Name registration: <a href=/name/bob.ltc>bob.ltc</a>,
    not counted: <a href=/inscription/2{64}i2>inscription 2</a> has the name</li>
  <li>Version 2 of <a href=/inscription/3{64}i3>site 3</a>:
    &lt;b&gt;hi&lt;/b&gt; · <a href=/ni/3{64}i3@2/>Visit</a>
    <div class=monospace>\\+a.html ~index.html -old.html</div>
  </li>
  <li>Site root: 4 versions · <a href=/ni/1{64}i1/>Visit</a></li>
</ul>
"
    );
  }
}
