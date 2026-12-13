//! Egress for containers: the `networkPolicy` a session carries, and the HTTP proxy that enforces
//! it.
//!
//! A container whose policy denies everything (`{}`, or an empty `allowedHosts`) and whose
//! harness calls no known model host runs with `--network none`. The packet's `modelHosts` are
//! platform egress: `{}` still reaches them through the proxy. Any other container joins an internal Docker network, which has no route
//! out, and gets `HTTP_PROXY` and `HTTPS_PROXY` pointing at this proxy on the network's gateway.
//! The proxy knows each container by its address and allows a request only when:
//!
//! - the host is not in `deniedHosts` (deny wins);
//! - `allowedHosts` is absent, or lists the host exactly (no wildcards; case is ignored);
//! - the host is not the Forge API's host, and none of its addresses is a loopback, link-local,
//!   unspecified or multicast address, the API's address, or the gateway.
//!
//! The proxy connects to the address it checked, so a second DNS answer cannot change it.

use serde_json::Value;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

const MAX_HEAD: usize = 16 * 1024;

/// What a session may reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Egress {
    /// No network at all.
    None,
    /// Through the proxy, under this policy.
    Proxy(Policy),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    /// `None` allows any host that is not denied.
    pub allow: Option<Vec<String>>,
    pub deny: Vec<String>,
}

fn hosts(v: Option<&Value>) -> Option<Vec<String>> {
    v.and_then(Value::as_array).map(|a| {
        a.iter()
            .filter_map(Value::as_str)
            .map(normalize)
            .filter(|h| !h.is_empty())
            .collect()
    })
}

/// Lower case, without a trailing dot or IPv6 brackets.
pub fn normalize(host: &str) -> String {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    h.strip_prefix('[')
        .and_then(|x| x.strip_suffix(']'))
        .map(str::to_string)
        .unwrap_or(h)
}

/// The egress for a packet's `networkPolicy` and `modelHosts`. Absent or null allows any host;
/// `{}` denies all but the model hosts. The model hosts are platform egress: a policy that lists
/// `allowedHosts` allows them too, and only `deniedHosts` refuses them.
pub fn egress(policy: Option<&serde_json::Map<String, Value>>, model_hosts: &[String]) -> Egress {
    let Some(p) = policy else {
        return Egress::Proxy(Policy::default());
    };
    let deny = hosts(p.get("deniedHosts")).unwrap_or_default();
    let model: Vec<String> = model_hosts
        .iter()
        .map(|h| normalize(h))
        .filter(|h| !h.is_empty() && !deny.contains(h))
        .collect();
    let mut allow = hosts(p.get("allowedHosts"));
    if allow.is_none() && p.get("deniedHosts").is_none() {
        // `{}` (or only `x-` keys): deny all non-platform egress.
        allow = Some(Vec::new());
    }
    if let Some(a) = allow.as_mut() {
        for h in &model {
            if !a.contains(h) {
                a.push(h.clone());
            }
        }
    }
    match &allow {
        Some(a) if a.iter().all(|h| deny.contains(h)) => Egress::None,
        _ => Egress::Proxy(Policy { allow, deny }),
    }
}

impl Policy {
    /// Why `host` is refused, if it is.
    pub fn refuses(&self, host: &str) -> Option<String> {
        let h = normalize(host);
        if self.deny.contains(&h) {
            return Some(format!("{h} is in deniedHosts"));
        }
        match &self.allow {
            Some(a) if !a.contains(&h) => Some(format!("{h} is not in allowedHosts")),
            _ => None,
        }
    }
}

/// Addresses that no container may reach, whatever its policy says.
#[derive(Clone, Debug, Default)]
pub struct Platform {
    /// The Forge API's host name, normalized.
    pub hosts: Vec<String>,
    /// The Forge API's addresses, and the gateway the proxy listens on.
    pub addrs: Vec<IpAddr>,
    /// Tests only: allow loopback targets.
    pub allow_loopback: bool,
}

impl Platform {
    fn refuses_host(&self, host: &str) -> Option<String> {
        let h = normalize(host);
        self.hosts
            .contains(&h)
            .then(|| format!("{h} is the Forge API, which sessions never reach"))
    }

    fn refuses_addr(&self, ip: IpAddr) -> Option<String> {
        let local = match ip {
            IpAddr::V4(v) => {
                (v.is_loopback() && !self.allow_loopback)
                    || v.is_link_local()
                    || v.is_unspecified()
                    || v.is_multicast()
                    || v.is_broadcast()
            }
            IpAddr::V6(v) => {
                (v.is_loopback() && !self.allow_loopback)
                    || v.is_unspecified()
                    || v.is_multicast()
                    || (v.segments()[0] & 0xffc0) == 0xfe80
                    || v.to_ipv4_mapped().is_some_and(|m| m.is_loopback() || m.is_link_local())
            }
        };
        if local {
            return Some(format!("{ip} is a local address"));
        }
        self.addrs
            .contains(&ip)
            .then(|| format!("{ip} is the Forge API or this runner's machine"))
    }
}

/// One container the proxy serves.
struct Client {
    policy: Policy,
    /// Where refusals are reported, such as the session log.
    log: Option<mpsc::Sender<String>>,
}

/// The proxy. It runs until the runner exits.
#[derive(Clone)]
pub struct Proxy {
    addr: SocketAddr,
    clients: Arc<Mutex<HashMap<IpAddr, Arc<Client>>>>,
}

impl Proxy {
    /// Listens on `bind`, port 0 for any free port.
    pub async fn start(bind: SocketAddr, platform: Platform) -> std::io::Result<Proxy> {
        let listener = TcpListener::bind(bind).await?;
        let addr = listener.local_addr()?;
        let clients: Arc<Mutex<HashMap<IpAddr, Arc<Client>>>> = Arc::default();
        let platform = Arc::new(platform);
        let table = clients.clone();
        tokio::spawn(async move {
            loop {
                let Ok((sock, peer)) = listener.accept().await else {
                    continue;
                };
                let client = table.lock().unwrap().get(&peer.ip()).cloned();
                let platform = platform.clone();
                tokio::spawn(async move {
                    let _ = serve(sock, client, &platform).await;
                });
            }
        });
        Ok(Proxy { addr, clients })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Serves the container at `ip` under `policy` until [`Proxy::remove`].
    pub fn add(&self, ip: IpAddr, policy: Policy, log: Option<mpsc::Sender<String>>) {
        self.clients
            .lock()
            .unwrap()
            .insert(ip, Arc::new(Client { policy, log }));
    }

    pub fn remove(&self, ip: IpAddr) {
        self.clients.lock().unwrap().remove(&ip);
    }
}

/// The target of a request head: `CONNECT host:port`, or an absolute `http://` URL.
pub fn target(head: &str) -> Result<(String, u16, bool), String> {
    let line = head.lines().next().unwrap_or("");
    let mut parts = line.split(' ');
    let (Some(method), Some(uri)) = (parts.next(), parts.next()) else {
        return Err("not an HTTP request".into());
    };
    let (authority, default_port, connect) = if method.eq_ignore_ascii_case("CONNECT") {
        (uri, 443, true)
    } else if let Some(rest) = uri.strip_prefix("http://") {
        (rest.split(['/', '?', '#']).next().unwrap_or(""), 80, false)
    } else {
        return Err(format!("the proxy takes CONNECT or http:// URLs, not `{method} {uri}`"));
    };
    let authority = authority.rsplit('@').next().unwrap_or("");
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, rest) = v6.split_once(']').ok_or("a bad IPv6 address")?;
        (h.to_string(), rest.strip_prefix(':').unwrap_or(""))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p),
            None => (authority.to_string(), ""),
        }
    };
    let port = if port.is_empty() {
        default_port
    } else {
        port.parse().map_err(|_| format!("`{port}` is not a port"))?
    };
    if host.is_empty() {
        return Err("the request names no host".into());
    }
    Ok((host, port, connect))
}

async fn refuse(sock: &mut TcpStream, code: &str, why: &str) {
    let body = format!("forge egress: {why}\n");
    let _ = sock
        .write_all(
            format!(
                "HTTP/1.1 {code}\r\nContent-Type: text/plain\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await;
}

async fn serve(mut sock: TcpStream, client: Option<Arc<Client>>, platform: &Platform) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(2048);
    let end = loop {
        let mut chunk = [0u8; 2048];
        let n = sock.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > MAX_HEAD {
            refuse(
                &mut sock,
                "431 Request Header Fields Too Large",
                "the request head is too large",
            )
            .await;
            return Ok(());
        }
    };
    let Some(client) = client else {
        refuse(&mut sock, "403 Forbidden", "this address is not a Forge session").await;
        return Ok(());
    };
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    let (host, port, connect) = match target(&head) {
        Ok(t) => t,
        Err(e) => {
            refuse(&mut sock, "400 Bad Request", &e).await;
            return Ok(());
        }
    };
    let denied = |why: String| {
        if let Some(log) = &client.log {
            let _ = log.try_send(format!("forge egress: refused {host}:{port}: {why}"));
        }
        why
    };
    if let Some(why) = platform.refuses_host(&host).or_else(|| client.policy.refuses(&host)) {
        refuse(&mut sock, "403 Forbidden", &denied(why)).await;
        return Ok(());
    }
    let addrs: Vec<SocketAddr> = match tokio::net::lookup_host((host.as_str(), port)).await {
        Ok(a) => a.collect(),
        Err(e) => {
            refuse(&mut sock, "502 Bad Gateway", &format!("cannot resolve {host}: {e}")).await;
            return Ok(());
        }
    };
    if let Some(why) = addrs.iter().find_map(|a| platform.refuses_addr(a.ip())) {
        refuse(&mut sock, "403 Forbidden", &denied(why)).await;
        return Ok(());
    }
    let mut upstream = match TcpStream::connect(&addrs[..]).await {
        Ok(u) => u,
        Err(e) => {
            refuse(
                &mut sock,
                "502 Bad Gateway",
                &format!("cannot connect to {host}:{port}: {e}"),
            )
            .await;
            return Ok(());
        }
    };
    if connect {
        sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await?;
        if buf.len() > end {
            upstream.write_all(&buf[end..]).await?;
        }
    } else {
        upstream.write_all(&buf).await?;
    }
    let _ = tokio::io::copy_bidirectional(&mut sock, &mut upstream).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn eg(v: Value) -> Egress {
        egress(v.as_object(), &[])
    }

    #[test]
    fn model_hosts_are_platform_egress() {
        let model = vec!["API.anthropic.com".to_string()];
        // `{}` still reaches the model, and nothing else.
        let Egress::Proxy(p) = egress(json!({}).as_object(), &model) else {
            panic!()
        };
        assert!(p.refuses("api.anthropic.com").is_none());
        assert!(p.refuses("evil.example").is_some());
        // An allow list gains the model host.
        let Egress::Proxy(p) = egress(json!({ "allowedHosts": ["github.com"] }).as_object(), &model) else {
            panic!()
        };
        assert!(p.refuses("github.com").is_none());
        assert!(p.refuses("api.anthropic.com").is_none());
        // Only deniedHosts refuses it.
        assert_eq!(
            egress(
                json!({ "allowedHosts": [], "deniedHosts": ["api.anthropic.com"] }).as_object(),
                &model
            ),
            Egress::None
        );
        // No policy: open, as before.
        assert_eq!(egress(None, &model), Egress::Proxy(Policy::default()));
    }

    #[test]
    fn policies() {
        assert_eq!(egress(None, &[]), Egress::Proxy(Policy::default()));
        assert_eq!(eg(json!({})), Egress::None);
        assert_eq!(eg(json!({ "x-note": 1 })), Egress::None);
        assert_eq!(eg(json!({ "allowedHosts": [] })), Egress::None);
        assert_eq!(
            eg(json!({ "allowedHosts": ["A.example"], "deniedHosts": ["a.example."] })),
            Egress::None
        );
        let Egress::Proxy(p) = eg(json!({ "deniedHosts": ["evil.example"] })) else {
            panic!()
        };
        assert!(p.refuses("EVIL.example").is_some());
        assert!(p.refuses("good.example").is_none());
        let Egress::Proxy(p) =
            eg(json!({ "allowedHosts": ["api.example", "*.example"], "deniedHosts": ["x.example"] }))
        else {
            panic!()
        };
        assert!(p.refuses("api.example").is_none());
        // No wildcards: `*.example` matches only itself.
        assert!(p.refuses("other.example").is_some());
    }

    #[test]
    fn targets() {
        assert_eq!(
            target("CONNECT a.example:443 HTTP/1.1\r\n").unwrap(),
            ("a.example".into(), 443, true)
        );
        assert_eq!(
            target("GET http://a.example/x HTTP/1.1\r\n").unwrap(),
            ("a.example".into(), 80, false)
        );
        assert_eq!(
            target("GET http://u@a.example:81?q HTTP/1.1\r\n").unwrap(),
            ("a.example".into(), 81, false)
        );
        assert_eq!(
            target("CONNECT [::1]:8443 HTTP/1.1\r\n").unwrap(),
            ("::1".into(), 8443, true)
        );
        assert!(target("GET /x HTTP/1.1\r\n").is_err());
        assert!(target("CONNECT a.example:x HTTP/1.1\r\n").is_err());
    }

    #[test]
    fn platform_addresses() {
        let p = Platform {
            hosts: vec!["forge.example".into()],
            addrs: vec!["10.0.0.5".parse().unwrap()],
            allow_loopback: false,
        };
        assert!(p.refuses_host("Forge.Example.").is_some());
        for ip in ["127.0.0.1", "169.254.169.254", "0.0.0.0", "10.0.0.5", "::1", "fe80::1"] {
            assert!(p.refuses_addr(ip.parse().unwrap()).is_some(), "{ip}");
        }
        assert!(p.refuses_addr("10.0.0.6".parse().unwrap()).is_none());
    }

    async fn ask(proxy: SocketAddr, head: &str) -> String {
        let mut s = TcpStream::connect(proxy).await.unwrap();
        s.write_all(head.as_bytes()).await.unwrap();
        let mut out = vec![0u8; 4096];
        let n = s.read(&mut out).await.unwrap();
        String::from_utf8_lossy(&out[..n]).into_owned()
    }

    #[tokio::test]
    async fn the_proxy_enforces_the_policy() {
        // An upstream that answers every connection with "pong".
        let up = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_port = up.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = up.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut b = [0u8; 1024];
                    let _ = s.read(&mut b).await;
                    let _ = s.write_all(b"pong").await;
                });
            }
        });
        let platform = Platform {
            hosts: vec!["forge-api.test".into()],
            addrs: vec![],
            allow_loopback: true,
        };
        let proxy = Proxy::start("127.0.0.1:0".parse().unwrap(), platform).await.unwrap();
        let at = proxy.addr();
        // Not a registered session.
        assert!(ask(at, "CONNECT 127.0.0.1:1 HTTP/1.1\r\n\r\n").await.contains("403"));

        let (tx, mut rx) = mpsc::channel(8);
        proxy.add(
            "127.0.0.1".parse().unwrap(),
            Policy {
                allow: Some(vec!["127.0.0.1".into(), "forge-api.test".into()]),
                deny: vec![],
            },
            Some(tx),
        );
        let ok = ask(at, &format!("CONNECT 127.0.0.1:{up_port} HTTP/1.1\r\n\r\nping")).await;
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        let denied = ask(at, "CONNECT other.test:443 HTTP/1.1\r\n\r\n").await;
        assert!(
            denied.contains("403") && denied.contains("not in allowedHosts"),
            "{denied}"
        );
        let api = ask(at, "GET http://forge-api.test/runs HTTP/1.1\r\n\r\n").await;
        assert!(api.contains("403") && api.contains("Forge API"), "{api}");
        assert!(rx.recv().await.unwrap().contains("other.test"));
        proxy.remove("127.0.0.1".parse().unwrap());
        assert!(
            ask(at, "CONNECT 127.0.0.1:1 HTTP/1.1\r\n\r\n")
                .await
                .contains("not a Forge session")
        );
    }
}
