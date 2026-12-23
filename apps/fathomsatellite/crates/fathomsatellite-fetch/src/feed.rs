//! Where files come from.

use base64::Engine as _;
use serde::{Deserialize, Serialize};

/// What a file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Holds {
    Elements,
    /// Elements to use only for satellites that no other source has.
    Fallback,
    Transmitters,
}

/// How the operator signs in at an address of their own.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Login {
    Password { user: String, password: String },
    Token { token: String },
}

/// Never shows the secret, also not in a log.
impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Login")
    }
}

impl Login {
    /// The value of the `Authorization` header.
    pub fn header(&self) -> String {
        match self {
            Self::Password { user, password } => {
                let both = format!("{user}:{password}");
                let both = base64::engine::general_purpose::STANDARD.encode(both);
                format!("Basic {both}")
            }
            Self::Token { token } => format!("Bearer {token}"),
        }
    }

    fn check(&self) -> Result<(), String> {
        let plain = |t: &str| t.len() <= 1000 && !t.chars().any(char::is_control);
        match self {
            Self::Password { user, password } => {
                if user.is_empty() || user.contains(':') || !plain(user) || !plain(password) {
                    return Err("this user name or password cannot be sent".into());
                }
            }
            Self::Token { token } => {
                if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) || !plain(token)
                {
                    return Err("this token cannot be sent".into());
                }
            }
        }
        Ok(())
    }
}

/// One file at one address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Feed {
    pub id: String,
    pub name: String,
    pub url: String,
    pub holds: Holds,
    /// Refreshed with the others. Nothing is asked for by itself while daily
    /// refresh is off.
    pub on: bool,
    /// Whom to thank, and the terms of the data.
    #[serde(default)]
    pub credit: String,
    #[serde(default)]
    pub login: Option<Login>,
    /// The operator added it, and can remove it.
    #[serde(default)]
    pub own: bool,
}

/// An address the operator adds.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewFeed {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub login: Option<Login>,
}

/// The feeds that every copy of the program knows.
pub(crate) fn known() -> Vec<Feed> {
    let feed = |id: &str, name: &str, url: &str, holds, on, credit: &str| Feed {
        id: id.into(),
        name: name.into(),
        url: url.into(),
        holds,
        on,
        credit: credit.into(),
        login: None,
        own: false,
    };
    vec![
        feed(
            "celestrak",
            "CelesTrak, amateur satellites",
            "https://celestrak.org/NORAD/elements/gp.php?GROUP=amateur&FORMAT=csv",
            Holds::Elements,
            true,
            "Orbital elements from CelesTrak",
        ),
        feed(
            "amsat",
            "AMSAT, amateur satellites",
            "https://www.amsat.org/tle/current/nasabare.txt",
            Holds::Elements,
            false,
            "Orbital elements from AMSAT",
        ),
        feed(
            "satnogs-elements",
            "SatNOGS, for satellites the others lack",
            "https://db.satnogs.org/api/tle/?format=json",
            Holds::Fallback,
            true,
            "Orbital elements from SatNOGS DB, CC BY-SA 4.0",
        ),
        feed(
            "satnogs-transmitters",
            "SatNOGS, transmitters",
            "https://db.satnogs.org/api/transmitters/?format=json&status=active",
            Holds::Transmitters,
            true,
            "Transmitter data by the volunteers of SatNOGS DB, CC BY-SA 4.0",
        ),
    ]
}

/// The site part of an address: what the time between requests is kept for.
pub(crate) fn host(url: &str) -> &str {
    let rest = url.strip_prefix("https://").unwrap_or(url);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// An address must be encrypted, and must not carry a login of its own, which
/// would show up wherever the address does.
pub(crate) fn check_url(url: &str) -> Result<(), String> {
    let wrong = |text: &str| Err(text.to_string());
    let Some(rest) = url.strip_prefix("https://") else {
        return wrong("the address must begin with https://");
    };
    if url.len() > 2000 || !url.bytes().all(|b| b.is_ascii_graphic()) {
        return wrong("this address cannot be used");
    }
    let host = host(url);
    if host.contains('@') {
        return wrong("leave the login out of the address and enter it by itself");
    }
    if host.is_empty() || rest.contains('#') || !host.contains('.') {
        return wrong("this address cannot be used");
    }
    Ok(())
}

/// Where announcements are sent, set up by the operator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Push {
    pub url: String,
    #[serde(default)]
    pub login: Option<Login>,
}

impl Push {
    pub(crate) fn check(self) -> Result<Self, String> {
        let url = self.url.trim().to_string();
        check_url(&url)?;
        if let Some(login) = &self.login {
            login.check()?;
        }
        Ok(Self { url, ..self })
    }

    /// Only the site. The rest of the address can be as good as a password.
    pub(crate) fn site(&self) -> &str {
        host(&self.url)
    }
}

impl NewFeed {
    pub(crate) fn check(self, id: String) -> Result<Feed, String> {
        let name = self.name.trim().to_string();
        if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
            return Err("give it a name of up to 60 characters".into());
        }
        let url = self.url.trim().to_string();
        check_url(&url)?;
        if let Some(login) = &self.login {
            login.check()?;
        }
        Ok(Feed {
            id,
            name,
            url,
            holds: Holds::Elements,
            on: true,
            credit: String::new(),
            login: self.login,
            own: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_addresses_are_encrypted_and_ask_for_what_the_sites_prefer() {
        for feed in known() {
            check_url(&feed.url).unwrap();
            assert!(!feed.credit.is_empty() && feed.login.is_none());
        }
        assert!(known()[0].url.ends_with("FORMAT=csv"));
        assert_eq!(host(&known()[0].url), "celestrak.org");
    }

    #[test]
    fn a_new_address_is_checked_and_a_secret_is_not_shown() {
        let new = |url: &str, login| {
            NewFeed {
                name: " Club ".into(),
                url: url.into(),
                login,
            }
            .check("own-1".into())
        };
        for bad in [
            "http://example.org/a",
            "file:///etc/passwd",
            "https://",
            "https://a:b@example.org/",
            "https://example.org/a b",
            "https://localhost/",
            "https://example.org/#x",
        ] {
            assert!(new(bad, None).is_err(), "{bad}");
        }
        let login = Login::Password {
            user: "club".into(),
            password: "secret".into(),
        };
        let feed = new("https://example.org/a.tle", Some(login)).unwrap();
        assert_eq!(feed.name, "Club");
        assert!(!format!("{feed:?}").contains("secret"));
        assert_eq!(feed.login.unwrap().header(), "Basic Y2x1YjpzZWNyZXQ=");
        for token in ["", "a b", "a\r\nX: y"] {
            let login = Login::Token {
                token: token.into(),
            };
            assert!(new("https://example.org/", Some(login)).is_err());
        }
    }
}
