//! Module that contains the shared blocking HTTP clients used for all network fetches.

use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use std::sync::OnceLock;
use std::time::Duration;

use crate::error::{Result, err};
use crate::install_method::{self, InstallMethod};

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
            .user_agent(user_agent())
            .redirect(redirect)
            .build()
            .map_err(|e| e.to_string())
    });
    match built {
        Ok(c) => Ok(c.clone()),
        Err(e) => Err(err(format!("failed to build HTTP client: {e}"))),
    }
}

/// User-Agent per the install and usage contract:
/// `kasetto/<version> (<os>; <arch>[; <channel>][; ci])`. Cloudflare counts
/// active installs on `dl.kasetto.dev` from it.
fn user_agent() -> String {
    build_user_agent(
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        install_method::detect().map(InstallMethod::channel),
        is_ci(std::env::var("CI").ok().as_deref()),
    )
}

fn build_user_agent(
    version: &str,
    os: &str,
    arch: &str,
    channel: Option<&str>,
    ci: bool,
) -> String {
    let mut ua = format!("kasetto/{version} ({os}; {arch}");
    if let Some(channel) = channel {
        ua.push_str("; ");
        ua.push_str(channel);
    }
    if ci {
        ua.push_str("; ci");
    }
    ua.push(')');
    ua
}

/// `CI` counts as set unless it is missing, empty, `0`, or `false`.
fn is_ci(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        let v = v.trim();
        !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_agent_with_channel() {
        assert_eq!(
            build_user_agent("3.16.2", "macos", "aarch64", Some("brew"), false),
            "kasetto/3.16.2 (macos; aarch64; brew)"
        );
    }

    #[test]
    fn user_agent_with_channel_and_ci() {
        assert_eq!(
            build_user_agent("1.5.0", "linux", "x86_64", Some("installer"), true),
            "kasetto/1.5.0 (linux; x86_64; installer; ci)"
        );
    }

    #[test]
    fn user_agent_omits_unknown_channel() {
        assert_eq!(
            build_user_agent("3.16.2", "windows", "x86_64", None, false),
            "kasetto/3.16.2 (windows; x86_64)"
        );
        assert_eq!(
            build_user_agent("3.16.2", "linux", "aarch64", None, true),
            "kasetto/3.16.2 (linux; aarch64; ci)"
        );
    }

    #[test]
    fn ci_is_set_by_any_truthy_value() {
        for v in ["true", "1", "yes", "TRUE", "github"] {
            assert!(is_ci(Some(v)), "{v}");
        }
    }

    #[test]
    fn ci_is_unset_when_missing_empty_zero_or_false() {
        assert!(!is_ci(None));
        for v in ["", " ", "0", "false", "False", "FALSE"] {
            assert!(!is_ci(Some(v)), "{v:?}");
        }
    }

    #[test]
    fn user_agent_names_this_build() {
        let ua = user_agent();
        let prefix = format!(
            "kasetto/{} ({}; {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        assert!(ua.starts_with(&prefix), "{ua}");
        assert!(ua.ends_with(')'), "{ua}");
    }
}
