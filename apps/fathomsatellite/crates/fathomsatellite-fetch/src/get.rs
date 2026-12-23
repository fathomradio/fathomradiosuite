//! One request to one site.

use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::CertificateDer;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};

use crate::Push;

/// More than any of the lists needs.
pub const MAX_BYTES: u64 = 32 * 1024 * 1024;

/// What to ask for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Want {
    pub url: String,
    /// The `Authorization` header, for an address of the operator's own.
    pub login: Option<String>,
    /// From the last answer, so an unchanged file is not sent again.
    pub etag: Option<String>,
    pub modified: Option<String>,
}

/// What a site said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
    pub etag: Option<String>,
    pub modified: Option<String>,
    /// Where the file moved, when the site says so.
    pub moved: Option<String>,
}

/// No answer, or only part of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub why: String,
    /// The site began to answer, so it must be left alone for a while.
    pub reached: bool,
}

/// Something that can ask a site.
pub trait Get: Send + Sync + 'static {
    /// # Errors
    ///
    /// No whole answer came.
    fn get(&self, want: &Want) -> Result<Answer, Failure>;

    /// Send a line of text there and say how the site answered.
    ///
    /// # Errors
    ///
    /// No answer came.
    fn post(&self, to: &Push, text: &str) -> Result<u16, Failure>;
}

/// The real thing. Moves are reported and not followed, so a login never goes
/// to another site and a changed address is noticed.
pub struct Https(ureq::Agent);

impl Https {
    /// Trust the certificates that this computer trusts.
    ///
    /// # Errors
    ///
    /// The system has none that can be read.
    pub fn new() -> Result<Self, String> {
        let found = rustls_native_certs::load_native_certs();
        if found.certs.is_empty() {
            let why = found.errors.first().map(ToString::to_string);
            let why = why.unwrap_or_else(|| "there are none".into());
            return Err(format!("the certificates of this computer: {why}"));
        }
        Ok(Self::trusting(&found.certs))
    }

    /// Trust these certificates and no others.
    pub fn trusting(certs: &[CertificateDer<'_>]) -> Self {
        let certs: Vec<_> = certs
            .iter()
            .map(|c| Certificate::from_der(c).to_owned())
            .collect();
        // Deprecated for its lack of post-quantum key exchange. What is asked
        // for here is public, and the other provider needs a C toolchain.
        #[allow(deprecated)]
        let crypto = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::new_with_certs(&certs))
            .unversioned_rustls_crypto_provider(Arc::new(crypto))
            .build();
        let config = ureq::Agent::config_builder()
            .https_only(true)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(Duration::from_secs(180)))
            .user_agent("satellite-tracker/0.1")
            .tls_config(tls)
            .build();
        Self(config.into())
    }
}

impl Get for Https {
    fn get(&self, want: &Want) -> Result<Answer, Failure> {
        let failure = |reached| {
            move |e: ureq::Error| Failure {
                why: e.to_string(),
                reached,
            }
        };
        let mut request = self.0.get(&want.url);
        for (name, value) in [
            ("Authorization", &want.login),
            ("If-None-Match", &want.etag),
            ("If-Modified-Since", &want.modified),
        ] {
            if let Some(value) = value {
                request = request.header(name, value);
            }
        }
        let mut answer = request.call().map_err(failure(false))?;
        let header = |name: &str| {
            let value = answer.headers().get(name)?;
            value.to_str().ok().map(str::to_owned)
        };
        let (etag, modified, moved) = (header("etag"), header("last-modified"), header("location"));
        let status = answer.status().as_u16();
        // Only a good answer is worth reading.
        let body = if status == 200 {
            let body = answer.body_mut().with_config().limit(MAX_BYTES);
            body.read_to_vec().map_err(failure(true))?
        } else {
            Vec::new()
        };
        Ok(Answer {
            status,
            body,
            etag,
            modified,
            moved,
        })
    }

    fn post(&self, to: &Push, text: &str) -> Result<u16, Failure> {
        let mut request = self.0.post(&to.url).config();
        // Later than this it is no news.
        request = request.timeout_global(Some(Duration::from_secs(20)));
        let mut request = request.build().content_type("text/plain; charset=utf-8");
        if let Some(login) = &to.login {
            request = request.header("Authorization", login.header());
        }
        match request.send(text) {
            Ok(answer) => Ok(answer.status().as_u16()),
            Err(e) => Err(Failure {
                why: e.to_string(),
                reached: false,
            }),
        }
    }
}
