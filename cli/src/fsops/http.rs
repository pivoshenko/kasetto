//! Module that contains the shared blocking HTTP clients used for all network fetches.

use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use std::sync::OnceLock;
use std::time::Duration;

use crate::error::{Result, err};

type Built = OnceLock<std::result::Result<Client, String>>;

static HTTP_CLIENT: Built = OnceLock::new();
static NO_REDIRECT_CLIENT: Built = OnceLock::new();

/// Shared client: avoids TLS/session setup on every asset or config fetch.
pub(crate) fn http_client() -> Result<Client> {
    shared(&HTTP_CLIENT, Policy::default())
}

/// Same settings as [`http_client`] but follows no redirect, so a credentialed
/// request can decide hop by hop which origin still receives its token.
pub(crate) fn http_client_no_redirect() -> Result<Client> {
    shared(&NO_REDIRECT_CLIENT, Policy::none())
}

fn shared(cell: &'static Built, redirect: Policy) -> Result<Client> {
    let built = cell.get_or_init(|| {
        // trust roots come from reqwest's rustls-tls + rustls-tls-native-roots features:
        // bundled webpki roots plus the platform store, so TLS-intercepting proxies work
        Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .user_agent(format!("kasetto/{}", env!("CARGO_PKG_VERSION")))
            .redirect(redirect)
            .build()
            .map_err(|e| e.to_string())
    });
    match built {
        Ok(c) => Ok(c.clone()),
        Err(e) => Err(err(format!("failed to build HTTP client: {e}"))),
    }
}
