//! Request settings (#1778): a site rule's or one download's own User-Agent, request headers
//! and number of connections, applied to the engine's request.

use mdm_ipc::siterules;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};

use crate::model::OwnRequest;

/// Headers a site rule or a download's own settings add (#1778): each replaces the one of its
/// name. A User-Agent among them goes to `agent` instead (the engine sends the download's
/// User-Agent on each of its connections, the browser-like one too). One the engine couldn't send
/// (a hand-edited file) is left out.
pub fn add_headers(headers: &mut HeaderMap, agent: &mut Option<String>, list: &[(String, String)]) {
    for (name, value) in list {
        if name.eq_ignore_ascii_case("user-agent") {
            *agent = Some(value.clone());
            continue;
        }
        if siterules::RESERVED_HEADERS
            .iter()
            .any(|r| r.eq_ignore_ascii_case(name))
        {
            continue;
        }
        if let (Ok(n), Ok(v)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            headers.insert(n, v);
        }
    }
}

/// `agent` chosen by the user (a site rule's, a download's own): sent as it is, never another
/// in its place (no fallback to MDM's former or own name when a site refuses it).
pub fn choose_agent(opts: &mut mdm_engine::Options, agent: String) {
    opts.speak_as(agent);
    opts.agent_fallback = None;
    opts.own_agent = None;
}

/// A download's own settings (`Item::own`) on top of what Options and the site rules gave it.
pub fn apply_own(
    own: &OwnRequest,
    headers: &mut HeaderMap,
    opts: &mut mdm_engine::Options,
    limit: u32,
) {
    let mut agent = None;
    add_headers(headers, &mut agent, &own.headers);
    if let Some(agent) = own.user_agent.clone().or(agent) {
        choose_agent(opts, agent);
    }
    if let Some(n) = own.connections {
        opts.max_connections = n.clamp(1, limit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_downloads_own_settings_come_last() {
        let own = OwnRequest {
            user_agent: None,
            headers: vec![
                ("User-Agent".into(), "Own/2".into()),
                ("X-Own".into(), "1".into()),
                ("Range".into(), "bytes=0-".into()),
            ],
            connections: Some(500),
        };
        let mut headers = HeaderMap::new();
        headers.insert("x-own", "rule".parse().unwrap());
        let mut opts = mdm_engine::Options {
            agent_fallback: Some("Fallback".into()),
            own_agent: Some("Own name".into()),
            ..Default::default()
        };
        apply_own(&own, &mut headers, &mut opts, 32);
        assert_eq!(headers.get("x-own").unwrap(), "1", "replaces the rule's");
        assert!(
            headers.get("range").is_none(),
            "MDM's own header isn't taken"
        );
        assert!(
            headers.get("user-agent").is_none(),
            "the User-Agent goes to the options"
        );
        assert_eq!(opts.user_agent, "Own/2");
        assert!(!opts.automatic_agent);
        assert_eq!(
            opts.agent_fallback, None,
            "the user's choice, never another"
        );
        assert_eq!(opts.own_agent, None);
        assert_eq!(opts.max_connections, 32, "never beyond the limit");
    }
}
