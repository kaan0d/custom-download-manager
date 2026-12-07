//! The system's proxy, and CDM's own requests outside a download.

use std::net::IpAddr;

/// The system's proxy for `url` (Windows' settings, or the environment's `HTTPS_PROXY`...), as
/// reqwest would use it; None: straight to the server.
pub fn system_proxy(url: &url::Url) -> Option<String> {
    let uri: http::Uri = url.as_str().parse().ok()?;
    hyper_util::client::proxy::matcher::Matcher::from_system()
        .intercept(&uri)
        .map(|i| i.uri().to_string())
}

/// A client builder for CDM's own requests (release lists), with the downloads' resolver and
/// the system's proxy (reqwest's default).
pub fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder().dns_resolver(crate::dns::client_resolver())
}

/// Whether a host (from a URL or a proxy address) is this computer.
pub fn is_this_computer(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_by_any_name() {
        assert!(is_this_computer("[::1]") && is_this_computer("LOCALHOST"));
        assert!(!is_this_computer("192.168.1.1"));
    }
}
