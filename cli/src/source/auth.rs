//! Module that contains environment-based credentials and HTTP auth hints for remote sources.
//!
//! A token goes only to a host its provider owns: the public GitHub, GitLab,
//! Bitbucket, and Gitea-family hosts, plus the self-hosted instances a user
//! names in `KASETTO_GITHUB_HOSTS`, `KASETTO_GITLAB_HOSTS`, or
//! `KASETTO_GITEA_HOSTS`. Host-shape heuristics (`gitlab.*`, `gitea.*`) still
//! pick the URL layout in `parse.rs`, but never unlock a token by themselves,
//! and nothing is ever sent over plain `http://`.

use reqwest::blocking::{RequestBuilder, Response};
use reqwest::header::LOCATION;

use crate::error::{Result, err};
use crate::fsops::{http_client, http_client_no_redirect};

use super::hosts::{extract_host, is_bitbucket_host, is_gitea_style_host, is_gitlab_host};

/// Self-hosted GitHub Enterprise Server hosts that may receive `GITHUB_TOKEN`.
pub(crate) const GITHUB_HOSTS_VAR: &str = "KASETTO_GITHUB_HOSTS";
/// Self-hosted GitLab hosts that may receive `GITLAB_TOKEN` / `CI_JOB_TOKEN`.
pub(crate) const GITLAB_HOSTS_VAR: &str = "KASETTO_GITLAB_HOSTS";
/// Self-hosted Gitea / Forgejo hosts that may receive `GITEA_TOKEN` and friends.
pub(crate) const GITEA_HOSTS_VAR: &str = "KASETTO_GITEA_HOSTS";

/// Redirect hops followed by hand for a credentialed request, matching reqwest's default limit.
const MAX_REDIRECTS: usize = 10;

/// Optional custom headers plus HTTP Basic credentials (Bitbucket Cloud).
pub(crate) struct UrlRequestAuth {
    pub headers: Vec<(String, String)>,
    pub basic: Option<(String, String)>,
}

impl UrlRequestAuth {
    fn none() -> Self {
        Self {
            headers: Vec::new(),
            basic: None,
        }
    }

    fn is_empty(&self) -> bool {
        self.headers.is_empty() && self.basic.is_none()
    }

    fn apply(&self, mut request: RequestBuilder) -> RequestBuilder {
        if let Some((user, pass)) = &self.basic {
            request = request.basic_auth(user, Some(pass));
        }
        for (key, value) in &self.headers {
            request = request.header(key, value);
        }
        request
    }

    /// GET `url` with these credentials. Redirects are followed by hand so the
    /// credentials go only to the origin they were chosen for: reqwest drops
    /// `Authorization` on a cross-host hop but keeps custom headers such as
    /// GitLab's `PRIVATE-TOKEN`.
    pub(crate) fn get(&self, url: &str) -> Result<Response> {
        if self.is_empty() {
            return Ok(http_client()?.get(url).send()?);
        }
        let client = http_client_no_redirect()?;
        let origin =
            reqwest::Url::parse(url).map_err(|e| err(format!("invalid URL {url}: {e}")))?;
        let mut current = origin.clone();
        for _ in 0..=MAX_REDIRECTS {
            let request = client.get(current.clone());
            let request = if same_origin(&origin, &current) {
                self.apply(request)
            } else {
                request
            };
            let response = request.send()?;
            if !response.status().is_redirection() {
                return Ok(response);
            }
            let Some(location) = response
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
            else {
                return Ok(response);
            };
            current = current
                .join(location)
                .map_err(|e| err(format!("invalid redirect from {current}: {e}")))?;
        }
        Err(err(format!("too many redirects fetching {url}")))
    }
}

fn same_origin(a: &reqwest::Url, b: &reqwest::Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Provider {
    GitHub,
    GitLab,
    Bitbucket,
    Gitea,
}

/// The provider whose token `host` may receive, or `None`. Exact matches only:
/// a public host, a subdomain of `gitlab.com`, or a host the user listed.
fn token_provider(host: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<Provider> {
    let host = host.to_ascii_lowercase();
    match host.as_str() {
        "github.com" | "api.github.com" | "raw.githubusercontent.com" | "codeload.github.com" => {
            return Some(Provider::GitHub);
        }
        "codeberg.org" | "www.codeberg.org" | "gitea.com" | "www.gitea.com" | "forgejo.org"
        | "www.forgejo.org" => return Some(Provider::Gitea),
        _ => {}
    }
    if host == "gitlab.com" || host.ends_with(".gitlab.com") {
        return Some(Provider::GitLab);
    }
    if is_bitbucket_host(&host) {
        return Some(Provider::Bitbucket);
    }
    [
        (GITHUB_HOSTS_VAR, Provider::GitHub),
        (GITLAB_HOSTS_VAR, Provider::GitLab),
        (GITEA_HOSTS_VAR, Provider::Gitea),
    ]
    .into_iter()
    .find(|(var, _)| host_listed(env(var).as_deref(), &host))
    .map(|(_, provider)| provider)
}

/// Whether `host` appears in a comma- or whitespace-separated host list.
fn host_listed(list: Option<&str>, host: &str) -> bool {
    list.is_some_and(|l| {
        l.split(|c: char| c == ',' || c.is_whitespace())
            .any(|h| !h.is_empty() && h.eq_ignore_ascii_case(host))
    })
}

/// Credentials for fetching `url` (a config file or an archive), chosen from
/// the URL's own scheme and host. Plain `http://` never carries a token.
pub(crate) fn auth_for_request_url(url: &str) -> UrlRequestAuth {
    auth_for_url_with(url, &|k| std::env::var(k).ok())
}

fn auth_for_url_with(url: &str, env: &dyn Fn(&str) -> Option<String>) -> UrlRequestAuth {
    let Some(rest) = url.strip_prefix("https://") else {
        return UrlRequestAuth::none();
    };
    // The raw authority, port and userinfo included: `github.com:8443` or
    // `github.com@evil.example` matches nothing and gets nothing
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    match token_provider(host, env) {
        Some(Provider::GitHub) => headers_only(github_auth_headers(env)),
        Some(Provider::GitLab) => headers_only(gitlab_auth_headers(env)),
        Some(Provider::Gitea) => headers_only(gitea_auth_headers(env)),
        Some(Provider::Bitbucket) => UrlRequestAuth {
            headers: Vec::new(),
            basic: bitbucket_basic_credentials(env),
        },
        None => UrlRequestAuth::none(),
    }
}

/// Whether a GitHub token is set, which switches github.com archives to the API endpoint.
pub(super) fn has_github_token() -> bool {
    !github_auth_headers(&|k| std::env::var(k).ok()).is_empty()
}

fn headers_only(headers: Vec<(String, String)>) -> UrlRequestAuth {
    UrlRequestAuth {
        headers,
        basic: None,
    }
}

pub(crate) fn auth_env_inline_help(url: &str) -> String {
    let env = |k: &str| std::env::var(k).ok();
    let Some(h) = extract_host(url) else {
        return "set GITHUB_TOKEN, GH_TOKEN, GITLAB_TOKEN, Bitbucket credentials (see docs), or CODEBERG_TOKEN / GITEA_TOKEN for private repositories.".into();
    };
    if url.starts_with("http://") {
        return "Kasetto never sends a token over http://, use the https:// URL for a private repository."
            .into();
    }
    let trusted = token_provider(&h, &env);
    if is_bitbucket_host(&h) {
        return "set BITBUCKET_EMAIL and BITBUCKET_TOKEN (Atlassian API token with repository read), \
             or BITBUCKET_USERNAME and BITBUCKET_APP_PASSWORD for Bitbucket Cloud."
            .into();
    }
    if trusted == Some(Provider::GitLab) || (trusted.is_none() && is_gitlab_host(&h)) {
        let mut msg =
            String::from("set GITLAB_TOKEN (or CI_JOB_TOKEN in GitLab CI) for private GitLab.");
        if trusted.is_none() {
            msg.push_str(&format!(
                " For self-hosted GitLab, also add {h} to {GITLAB_HOSTS_VAR} so the token is sent there."
            ));
        }
        return msg;
    }
    if trusted == Some(Provider::Gitea) || (trusted.is_none() && is_gitea_style_host(&h)) {
        let mut msg = String::from(
            "set CODEBERG_TOKEN, GITEA_TOKEN, or FORGEJO_TOKEN for private Codeberg (or other Gitea/Forgejo) repositories.",
        );
        if trusted.is_none() {
            msg.push_str(&format!(
                " For a self-hosted instance, also add {h} to {GITEA_HOSTS_VAR} so the token is sent there."
            ));
        }
        return msg;
    }
    let mut msg = String::from("set GITHUB_TOKEN or GH_TOKEN for private GitHub.");
    if trusted.is_none() {
        msg.push_str(&format!(
            " For GitHub Enterprise Server, also add {h} to {GITHUB_HOSTS_VAR} so the token is sent there."
        ));
    }
    msg
}

/// Extra context for HTTP failures when fetching remote config or repo archives (issue #11).
pub(crate) fn http_fetch_auth_hint(url: &str, status: u16) -> String {
    match status {
        401 | 403 => format!(" - {}", auth_env_inline_help(url)),
        404 => format!(
            " - if the repo or file is private, {}",
            auth_env_inline_help(url)
        ),
        _ => String::new(),
    }
}

fn bitbucket_basic_credentials(env: &dyn Fn(&str) -> Option<String>) -> Option<(String, String)> {
    if let (Some(email), Some(token)) = (env("BITBUCKET_EMAIL"), env("BITBUCKET_TOKEN")) {
        return Some((email, token));
    }
    if let (Some(user), Some(pass)) = (env("BITBUCKET_USERNAME"), env("BITBUCKET_APP_PASSWORD")) {
        return Some((user, pass));
    }
    None
}

fn first_env_var(env: &dyn Fn(&str) -> Option<String>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| env(k))
}

fn gitea_auth_headers(env: &dyn Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    match first_env_var(env, &["GITEA_TOKEN", "CODEBERG_TOKEN", "FORGEJO_TOKEN"]) {
        Some(token) => vec![("Authorization".to_string(), format!("token {token}"))],
        None => Vec::new(),
    }
}

fn gitlab_auth_headers(env: &dyn Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    if let Some(token) = env("GITLAB_TOKEN") {
        vec![("PRIVATE-TOKEN".to_string(), token)]
    } else if let Some(token) = env("CI_JOB_TOKEN") {
        vec![("JOB-TOKEN".to_string(), token)]
    } else {
        Vec::new()
    }
}

fn github_auth_headers(env: &dyn Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    match first_env_var(env, &["GITHUB_TOKEN", "GH_TOKEN"]) {
        Some(token) => vec![("Authorization".to_string(), format!("Bearer {token}"))],
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every token variable set, plus the given opt-in lists.
    fn env_with(extra: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let mut vars: Vec<(String, String)> = [
            ("GITHUB_TOKEN", "gh"),
            ("GITLAB_TOKEN", "gl"),
            ("GITEA_TOKEN", "gt"),
            ("BITBUCKET_EMAIL", "e"),
            ("BITBUCKET_TOKEN", "bt"),
        ]
        .iter()
        .chain(extra)
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
        vars.reverse();
        move |k| {
            vars.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.clone())
        }
    }

    fn header_names(auth: &UrlRequestAuth) -> Vec<String> {
        let mut names: Vec<String> = auth.headers.iter().map(|(k, _)| k.clone()).collect();
        if auth.basic.is_some() {
            names.push("basic".into());
        }
        names
    }

    #[test]
    fn unknown_host_gets_no_credentials() {
        let env = env_with(&[]);
        for url in [
            "https://evil.example/o/r/archive/main.tar.gz",
            "https://evil.example/group/sub/proj",
            "https://gitlab.evil.example/api/v4/projects/a%2Fb/repository/archive.tar.gz",
            "https://gitea.evil.example/o/r/archive/main.tar.gz",
            "https://github.com.evil.example/o/r",
            "https://github.com@evil.example/o/r",
            "https://evilgitlab.com/a/b",
        ] {
            assert!(
                auth_for_url_with(url, &env).is_empty(),
                "{url} got {:?}",
                header_names(&auth_for_url_with(url, &env))
            );
        }
    }

    #[test]
    fn plain_http_gets_no_credentials() {
        let env = env_with(&[(GITHUB_HOSTS_VAR, "ghe.example.com")]);
        for url in [
            "http://github.com/o/r",
            "http://raw.githubusercontent.com/o/r/main/kasetto.yaml",
            "http://gitlab.com/a/b",
            "http://bitbucket.org/w/r",
            "http://codeberg.org/o/r",
            "http://ghe.example.com/o/r",
        ] {
            assert!(auth_for_url_with(url, &env).is_empty(), "{url}");
        }
    }

    #[test]
    fn public_hosts_keep_their_provider_token() {
        let env = env_with(&[]);
        let github = auth_for_url_with("https://github.com/o/r/archive/main.tar.gz", &env);
        assert_eq!(
            github.headers,
            vec![("Authorization".into(), "Bearer gh".into())]
        );
        for url in [
            "https://api.github.com/repos/o/r/tarball/main",
            // A GitHub blob config URL is rewritten to this host before the fetch
            "https://raw.githubusercontent.com/o/r/main/kasetto.yaml",
            "https://codeload.github.com/o/r/tar.gz/main",
        ] {
            assert_eq!(
                header_names(&auth_for_url_with(url, &env)),
                ["Authorization"],
                "{url}"
            );
        }
        assert_eq!(
            header_names(&auth_for_url_with("https://gitlab.com/a/b", &env)),
            ["PRIVATE-TOKEN"]
        );
        assert_eq!(
            header_names(&auth_for_url_with(
                "https://bitbucket.org/w/r/get/main.tar.gz",
                &env
            )),
            ["basic"]
        );
        assert_eq!(
            auth_for_url_with("https://codeberg.org/o/r/archive/main.tar.gz", &env).headers,
            vec![("Authorization".into(), "token gt".into())]
        );
    }

    #[test]
    fn configured_self_hosted_hosts_get_their_provider_token() {
        let env = env_with(&[
            (GITHUB_HOSTS_VAR, "ghe.example.com, ghe2.example.com"),
            (GITLAB_HOSTS_VAR, "gitlab.example.com"),
            (GITEA_HOSTS_VAR, "git.example.org"),
        ]);
        assert_eq!(
            auth_for_url_with(
                "https://GHE2.example.com/acme/pack/archive/main.tar.gz",
                &env
            )
            .headers,
            vec![("Authorization".into(), "Bearer gh".into())]
        );
        assert_eq!(
            header_names(&auth_for_url_with("https://gitlab.example.com/a/b/c", &env)),
            ["PRIVATE-TOKEN"]
        );
        assert_eq!(
            auth_for_url_with("https://git.example.org/o/r/archive/main.tar.gz", &env).headers,
            vec![("Authorization".into(), "token gt".into())]
        );
        // Listing one host never covers another
        assert!(auth_for_url_with("https://ghe3.example.com/o/r", &env).is_empty());
    }

    /// A credentialed request redirected to another origin must not carry the
    /// token there. reqwest strips `Authorization` itself but not GitLab's
    /// `PRIVATE-TOKEN`, so this drives two loopback listeners on different ports.
    #[test]
    fn credentials_do_not_follow_a_cross_origin_redirect() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        fn serve_once(listener: TcpListener, response: String) -> std::thread::JoinHandle<String> {
            std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buf = Vec::new();
                let mut chunk = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = stream.read(&mut chunk).expect("read");
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                stream.write_all(response.as_bytes()).expect("write");
                String::from_utf8_lossy(&buf).to_ascii_lowercase()
            })
        }

        let second = TcpListener::bind("127.0.0.1:0").expect("bind second");
        let second_url = format!("http://{}/final", second.local_addr().expect("addr"));
        let first = TcpListener::bind("127.0.0.1:0").expect("bind first");
        let first_url = format!("http://{}/start", first.local_addr().expect("addr"));

        let first_seen = serve_once(
            first,
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {second_url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ),
        );
        let second_seen = serve_once(
            second,
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_string(),
        );

        let auth = headers_only(vec![("PRIVATE-TOKEN".into(), "secret-token".into())]);
        let response = auth.get(&first_url).expect("request");
        assert_eq!(response.status().as_u16(), 200);

        assert!(
            first_seen
                .join()
                .expect("first")
                .contains("private-token: secret-token")
        );
        let second_request = second_seen.join().expect("second");
        assert!(
            !second_request.contains("private-token"),
            "token reached the redirect target: {second_request}"
        );
    }

    #[test]
    fn http_fetch_auth_hint_mentions_github_token_for_github_host() {
        let h = http_fetch_auth_hint("https://github.com/org/private", 403);
        assert!(h.contains("GITHUB_TOKEN") || h.contains("GH_TOKEN"), "{h}");
    }

    #[test]
    fn http_fetch_auth_hint_names_the_opt_in_for_an_unlisted_host() {
        let h = http_fetch_auth_hint("https://ghe.unlisted.example/org/private", 404);
        assert!(h.contains(GITHUB_HOSTS_VAR), "{h}");
        let h = http_fetch_auth_hint("https://gitlab.unlisted.example/group/proj", 401);
        assert!(h.contains(GITLAB_HOSTS_VAR), "{h}");
    }

    #[test]
    fn http_fetch_auth_hint_mentions_gitlab_token_for_gitlab_host() {
        let h = http_fetch_auth_hint("https://gitlab.com/group/proj", 401);
        assert!(h.contains("GITLAB_TOKEN"), "{h}");
    }

    #[test]
    fn http_fetch_auth_hint_mentions_bitbucket_env_for_bitbucket_host() {
        let h = http_fetch_auth_hint("https://bitbucket.org/ws/r", 403);
        assert!(
            h.contains("BITBUCKET_EMAIL") || h.contains("BITBUCKET_USERNAME"),
            "{h}"
        );
    }

    #[test]
    fn http_fetch_auth_hint_mentions_gitea_token_for_codeberg_host() {
        let h = http_fetch_auth_hint("https://codeberg.org/u/r", 401);
        assert!(
            h.contains("CODEBERG_TOKEN")
                || h.contains("GITEA_TOKEN")
                || h.contains("FORGEJO_TOKEN"),
            "{h}"
        );
    }
}
