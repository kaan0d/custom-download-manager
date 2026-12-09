//! CDM's own requests outside a download.

/// A client builder for CDM's own requests, with the downloads' resolver. Straight to the
/// server, as downloads go: CDM has no proxy setting, and a proxy variable another program left
/// behind must not turn its requests away.
pub fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .no_proxy()
        .dns_resolver(crate::dns::client_resolver())
}
