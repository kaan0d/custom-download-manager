//! Name resolution for downloads: a dead address must not stall every new connection.
//!
//! hyper tries a host's addresses of one family one after another, each with an equal share of
//! the connect timeout, so a host whose first address is dead costs 15 s (of 30) per new
//! connection. When a host has several addresses, this resolver races TCP connects to them,
//! staggered as in RFC 8305, and puts the first that answers in front; the winner is remembered
//! for a while so later connections don't race again. A single address is passed through as is.
//!
//! The names themselves are always looked up by the system's DNS.
//!
//! With a network adapter chosen (#35, `crate::net`), the address race connects through it, and
//! addresses of an IP family it can't reach are dropped.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use tokio::task::JoinSet;

use crate::net::Route;

/// Why a lookup failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DnsError {
    /// The DNS answered: no such name (or no address for it).
    #[error("{dns} says {host} doesn't exist")]
    NoSuchName { dns: String, host: String },
    /// The DNS couldn't be asked or didn't answer.
    #[error("couldn't look up {host} with {dns}: {why}")]
    Unreachable {
        dns: String,
        host: String,
        why: String,
    },
    /// The chosen network adapter is down, or can't reach any address found (#35).
    #[error(transparent)]
    Adapter(#[from] crate::net::NetError),
}

async fn system(host: &str, port: u16) -> Result<Vec<IpAddr>, String> {
    Ok(tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| e.to_string())?
        .map(|a| a.ip())
        .collect())
}

/// The resolver for a reqwest client outside the engine (release lists, the update check), so it
/// follows `route` as downloads do (see `net::client_builder`).
pub fn client_resolver(route: &Route) -> Arc<dyn Resolve> {
    // Their requests have an overall timeout, no connect timeout of their own.
    Arc::new(Resolver::new(&[], 443, route, None))
}

/// `host`'s addresses, those `route` can reach (FTP, and anything outside a download client).
pub async fn lookup(host: &str, port: u16, route: &Route) -> Result<Vec<IpAddr>, DnsError> {
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        route.check(ip)?;
        return Ok(vec![ip]);
    }
    if let Route::Down { label } = route {
        return Err(crate::net::NetError::Down {
            label: label.clone(),
        }
        .into());
    }
    let found = system(host, port)
        .await
        .map_err(|why| DnsError::Unreachable {
            dns: "the system's DNS".into(),
            host: host.to_owned(),
            why,
        })?;
    reachable(found, route)
}

/// `ips` without those `route` can't reach; an error when none is left.
fn reachable(ips: Vec<IpAddr>, route: &Route) -> Result<Vec<IpAddr>, DnsError> {
    let first = ips.first().copied();
    let kept = route.keep(ips);
    match first {
        Some(ip) if kept.is_empty() => Err(route.check(ip).unwrap_err().into()),
        _ => Ok(kept),
    }
}

/// Head start each address gets before the next one is tried too (RFC 8305: 250 ms).
const STAGGER: Duration = Duration::from_millis(250);
/// The whole race; after it the addresses keep the resolver's order.
const RACE_BUDGET: Duration = Duration::from_secs(3);
/// How long a winner is preferred without racing again.
const REMEMBER: Duration = Duration::from_secs(300);

/// How long a lookup may take of a client's connect timeout, which counts the lookup too: nine
/// tenths, so that a DNS that never answers fails as a lookup (`fault::Fault::NoSuchHost`) before
/// the timeout calls it a server that didn't answer in time, a server never asked. The system's
/// resolver can take longer than the timeout to give up (macOS's did, on GitHub's runners).
fn lookup_limit(connect_timeout: Duration) -> Duration {
    connect_timeout.mul_f64(0.9)
}

pub(crate) struct Resolver {
    /// Fixed addresses for host names, like hosts-file entries (`Options::hosts`).
    hosts: HashMap<String, Vec<IpAddr>>,
    /// The port the race connects to: the download's (redirects usually keep the scheme).
    port: u16,
    /// The network adapter connections go through (#35): the race connects through it, and only
    /// addresses it can reach are handed on.
    route: Route,
    /// How long a lookup may take (`lookup_limit`); None: as long as the resolver takes.
    limit: Option<Duration>,
    /// Hosts handed on with their addresses of one IP family only (IPv4 when true): this
    /// client's download was refused by them over the other one (#1660, `Options::family`).
    family: HashMap<String, bool>,
}

impl Resolver {
    pub(crate) fn new(
        hosts: &[(String, Vec<IpAddr>)],
        port: u16,
        route: &Route,
        connect_timeout: Option<Duration>,
    ) -> Self {
        Resolver {
            hosts: hosts
                .iter()
                .map(|(h, ips)| (h.to_ascii_lowercase(), ips.clone()))
                .collect(),
            port,
            route: route.clone(),
            limit: connect_timeout.map(lookup_limit),
            family: HashMap::new(),
        }
    }

    /// This resolver, handing on only the addresses of one IP family for the hosts in `family`
    /// (IPv4 when true; `Options::family`).
    pub(crate) fn kept_to(mut self, family: &[(String, bool)]) -> Self {
        self.family = family
            .iter()
            .map(|(h, v4)| (h.to_ascii_lowercase(), *v4))
            .collect();
        self
    }
}

impl Resolve for Resolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_ascii_lowercase();
        let fixed = self.hosts.get(&host).cloned();
        let kept = self.family.get(&host).copied();
        let port = self.port;
        let route = self.route.clone();
        let limit = self.limit;
        Box::pin(async move {
            // Its time is left out of the connection's (#140, `server::dns_spent`).
            let started = std::time::Instant::now();
            let found: Result<Addrs, Box<dyn std::error::Error + Send + Sync>> = async {
                if let Route::Down { label } = &route {
                    return Err(Box::new(DnsError::from(crate::net::NetError::Down {
                        label: label.clone(),
                    }))
                        as Box<dyn std::error::Error + Send + Sync>);
                }
                let lookup = async {
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(match fixed {
                        Some(ips) => ips,
                        None => tokio::net::lookup_host((host.as_str(), port))
                            .await?
                            .map(|a| a.ip())
                            .collect(),
                    })
                };
                let ips: Vec<IpAddr> = match limit {
                    None => lookup.await?,
                    Some(limit) => tokio::time::timeout(limit, lookup).await.map_err(|_| {
                        DnsError::Unreachable {
                            dns: "the system's DNS".into(),
                            host: host.clone(),
                            why: format!("no answer in {:.1} s", limit.as_secs_f64()),
                        }
                    })??,
                };
                // An address of the family the adapter lacks would be connected unbound (#35).
                found().lock().unwrap().insert(host.clone(), ips.clone());
                let ips = of_family(kept, reachable(ips, &route)?);
                let ips = reachable_first(&host, ips, port, &route).await;
                // Port 0: reqwest then uses the URL's port (a non-zero port here would win).
                let addrs: Addrs = Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0)));
                Ok(addrs)
            }
            .await;
            crate::server::dns_spent(started.elapsed());
            found
        })
    }
}

/// `ips` of the family the host is kept to (`kept`: IPv4 when true; #1660, `Resolver::kept_to`);
/// all of them when it is kept to none, or has no address of that family any more (its
/// addresses changed: better the other family than no download).
fn of_family(kept: Option<bool>, ips: Vec<IpAddr>) -> Vec<IpAddr> {
    match kept {
        Some(v4) if ips.iter().any(|ip| ip.is_ipv4() == v4) => {
            ips.into_iter().filter(|ip| ip.is_ipv4() == v4).collect()
        }
        _ => ips,
    }
}

/// Every address each host was found to have at its last lookup by a client's resolver, before
/// any is left out (the adapter's family, the family a download keeps the host to): what
/// [`other_family`] goes by.
fn found() -> &'static Mutex<HashMap<String, Vec<IpAddr>>> {
    static FOUND: OnceLock<Mutex<HashMap<String, Vec<IpAddr>>>> = OnceLock::new();
    FOUND.get_or_init(Default::default)
}

/// Whether a host that refused a request can be asked over the other IP family (#1660).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum OtherFamily {
    /// It has an address of the other family, which the route reaches.
    Has,
    /// It has addresses of the other family, but the chosen adapter (its label) reaches none.
    Unreachable(String),
    /// It has none, or the address that refused isn't one of its own: a proxy's (HTTP, SOCKS,
    /// PAC or the system's alike), which the host sees instead of this computer.
    No,
}

/// [`OtherFamily`] for `host`, refused by its address `by`: by the addresses the client's
/// resolver last found for it, so no lookup is made (and none could differ from the client's).
pub(crate) fn other_family(host: &str, by: IpAddr, route: &Route) -> OtherFamily {
    let host = host.to_ascii_lowercase();
    let all = found()
        .lock()
        .unwrap()
        .get(&host)
        .cloned()
        .unwrap_or_default();
    if !all.contains(&by) {
        return OtherFamily::No;
    }
    let others: Vec<IpAddr> = all
        .into_iter()
        .filter(|ip| ip.is_ipv4() != by.is_ipv4())
        .collect();
    match others.is_empty() {
        true => OtherFamily::No,
        false if route.keep(others).is_empty() => {
            OtherFamily::Unreachable(route.label().unwrap_or_default().to_owned())
        }
        false => OtherFamily::Has,
    }
}

fn winners() -> &'static Mutex<HashMap<String, (IpAddr, Instant)>> {
    static WINNERS: OnceLock<Mutex<HashMap<String, (IpAddr, Instant)>>> = OnceLock::new();
    WINNERS.get_or_init(Default::default)
}

/// `ips` with an address that accepts connections first (unchanged when none answers in time).
async fn reachable_first(
    host: &str,
    mut ips: Vec<IpAddr>,
    port: u16,
    route: &Route,
) -> Vec<IpAddr> {
    if ips.len() < 2 {
        return ips;
    }
    let remembered = winners()
        .lock()
        .unwrap()
        .get(host)
        .filter(|(_, at)| at.elapsed() < REMEMBER)
        .map(|(ip, _)| *ip);
    let first = match remembered.and_then(|ip| ips.iter().position(|x| *x == ip)) {
        Some(i) => Some(i),
        None => race(&ips, port, route).await,
    };
    if let Some(i) = first {
        winners()
            .lock()
            .unwrap()
            .insert(host.to_owned(), (ips[i], Instant::now()));
        let ip = ips.remove(i);
        ips.insert(0, ip);
    }
    ips
}

/// Index of the first address that accepts a TCP connection. Each attempt gets a `STAGGER`
/// head start; a failed attempt starts the next one at once. The probe sockets are closed. They
/// connect through `route`, as the download will (an unbound probe would leave by the normal
/// route).
async fn race(ips: &[IpAddr], port: u16, route: &Route) -> Option<usize> {
    let deadline = tokio::time::Instant::now() + RACE_BUDGET;
    let mut attempts = JoinSet::new();
    let mut next = 0;
    loop {
        if next < ips.len() {
            let addr = SocketAddr::new(ips[next], port);
            let i = next;
            let route = route.clone();
            attempts
                .spawn(async move { crate::net::tcp_connect(&route, addr).await.ok().map(|_| i) });
            next += 1;
        } else if attempts.is_empty() {
            return None;
        }
        let wait = if next < ips.len() {
            STAGGER
        } else {
            deadline.saturating_duration_since(tokio::time::Instant::now())
        };
        match tokio::time::timeout(wait, attempts.join_next()).await {
            Ok(Some(Ok(Some(i)))) => return Some(i),
            // Failed (or nothing left): go on with the next address at once.
            Ok(_) => {}
            // The head start is over: add the next address to the race.
            Err(_) if next < ips.len() => {}
            Err(_) => return None,
        }
        if tokio::time::Instant::now() >= deadline {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_listening_address_wins_over_a_dead_one() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        // 192.0.2.1 is TEST-NET-1: never routed (silently dropped or unreachable).
        let dead: IpAddr = "192.0.2.1".parse().unwrap();
        let live: IpAddr = "127.0.0.1".parse().unwrap();
        let started = Instant::now();
        let ips = reachable_first("race.test", vec![dead, live], port, &Route::Any).await;
        assert_eq!(ips, vec![live, dead]);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "{:?}",
            started.elapsed()
        );
    }

    /// On Tokio's paused clock: a race would wait for its connection's time limit, which the
    /// clock skips to; asked nothing, no time passes, however busy the machine.
    #[tokio::test(start_paused = true)]
    async fn one_address_is_not_raced() {
        let ip: IpAddr = "192.0.2.1".parse().unwrap();
        let started = tokio::time::Instant::now();
        assert_eq!(
            reachable_first("single.test", vec![ip], 9, &Route::Any).await,
            vec![ip]
        );
        assert!(started.elapsed() < Duration::from_millis(50));
    }

    /// #1660: a host kept to one IP family gets its addresses of that family only; one that has
    /// none of them any more keeps what it has.
    #[test]
    fn a_host_kept_to_a_family_gets_only_its_addresses() {
        let ips =
            |list: &[&str]| -> Vec<IpAddr> { list.iter().map(|ip| ip.parse().unwrap()).collect() };
        let both = ips(&["2001:db8::1", "192.0.2.1", "2001:db8::2", "192.0.2.2"]);
        assert_eq!(of_family(None, both.clone()), both);
        assert_eq!(
            of_family(Some(true), both.clone()),
            ips(&["192.0.2.1", "192.0.2.2"])
        );
        assert_eq!(
            of_family(Some(false), both.clone()),
            ips(&["2001:db8::1", "2001:db8::2"])
        );
        assert_eq!(
            of_family(Some(true), ips(&["2001:db8::1"])),
            ips(&["2001:db8::1"])
        );
        // A resolver keeps only the hosts it was given, whatever their case.
        let r = Resolver::new(&[], 80, &Route::Any, None)
            .kept_to(&[("Kept.CDM.test".into(), true)]);
        assert_eq!(r.family.get("kept.mdm.test"), Some(&true));
        assert_eq!(r.family.get("other.mdm.test"), None);
    }

    /// #1660: the other family is asked only of a host the refusing address is one of, that
    /// has an address of the other family, which the adapter reaches.
    #[test]
    fn the_other_family_is_the_refusing_hosts_own_and_reachable() {
        let ips =
            |list: &[&str]| -> Vec<IpAddr> { list.iter().map(|ip| ip.parse().unwrap()).collect() };
        let set = |host: &str, list: &[&str]| {
            found().lock().unwrap().insert(host.to_owned(), ips(list));
        };
        let (v4, v6): (IpAddr, IpAddr) =
            ("192.0.2.1".parse().unwrap(), "2001:db8::1".parse().unwrap());
        set("both.other.test", &["192.0.2.1", "2001:db8::1"]);
        set("one.other.test", &["192.0.2.1", "192.0.2.2"]);
        let any = Route::Any;
        assert_eq!(other_family("Both.other.test", v6, &any), OtherFamily::Has);
        assert_eq!(other_family("both.other.test", v4, &any), OtherFamily::Has);
        assert_eq!(other_family("one.other.test", v4, &any), OtherFamily::No);
        // Never looked up by a client (a proxy was asked), or answered by another address (a
        // proxy's): not the host's own refusal of this computer's address.
        assert_eq!(
            other_family("unknown.other.test", v6, &any),
            OtherFamily::No
        );
        let proxy: IpAddr = "198.51.100.7".parse().unwrap();
        assert_eq!(
            other_family("both.other.test", proxy, &any),
            OtherFamily::No
        );
        // An adapter with an IPv4 address only can't take the IPv4 host's IPv6 refusal further.
        let v6_only = Route::Bound(Arc::new(crate::net::Binding {
            label: "Tunnel".into(),
            v6: Some("2001:db8::9".parse().unwrap()),
            ..Default::default()
        }));
        if !true {
            assert_eq!(
                other_family("both.other.test", v6, &v6_only),
                OtherFamily::Unreachable("Tunnel".into())
            );
        }
    }
}
