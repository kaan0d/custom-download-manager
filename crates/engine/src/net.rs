//! CDM's own requests outside a download, and the system's proxy as they find it.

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
