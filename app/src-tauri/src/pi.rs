//! Talking to the WoW: Forever plugin's receiver on the Pi (plain HTTP on the
//! home network, port 5771 by default, API under `/wowf/v1`).
//!
//! Security notes for reviewers:
//! - Plain HTTP, because the Pi has no certificate a home network could
//!   verify. Someone able to watch home-network traffic could read what's
//!   sent: WoW character data and the device token, which only lets its
//!   holder send character data to that display. No passwords or Battle.net
//!   credentials ever pass through here.
//! - Replies are capped at [`MAX_REPLY`] bytes, so a misbehaving device on the
//!   network can't make the app use unbounded memory.
//! - The display is recognised by the random `id` it reported at pairing (see
//!   [`Hello::id`]), not just by hostname, when the app looks for it again.

use std::collections::BTreeMap;
use std::io::Write;
use std::time::{Duration, Instant};

use flate2::write::GzEncoder;
use flate2::Compression;
use mdns_sd::{ServiceDaemon, ServiceEvent};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::wow::SavedFile;

/// The plugin's default port (its "App port" setting).
pub const DEFAULT_PORT: u16 = 5771;
/// The mDNS service type the plugin advertises.
const SERVICE: &str = "_wowforever._tcp.local.";
/// Largest reply read from a display. Real replies are a few hundred bytes.
const MAX_REPLY: u64 = 1024 * 1024;

/// Why a request to the display failed, in words the window can show.
#[derive(Debug)]
pub enum PiError {
    /// The Pi no longer knows this PC (it was unpaired there).
    Unpaired,
    /// The Pi answered with an error.
    Refused(String),
    /// The Pi could not be reached.
    Offline(String),
}

impl std::fmt::Display for PiError {
    /// The message shown in the window and the tray.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PiError::Unpaired => write!(f, "This PC is no longer paired with the display"),
            PiError::Refused(m) => write!(f, "{m}"),
            PiError::Offline(m) => write!(f, "Can't reach the display ({m})"),
        }
    }
}

/// A display found on the network by mDNS.
#[derive(Serialize, Clone, Debug)]
pub struct Found {
    /// Its hostname, e.g. `ledpi`.
    pub name: String,
    /// `address:port` to reach it.
    pub host: String,
}

/// The display's answer to `GET /hello`.
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Hello {
    /// Always `"wow-forever"` for a real display.
    pub service: String,
    /// The Pi's hostname.
    pub host: String,
    /// A random id made once per plugin install (older plugin versions don't send it).
    #[serde(default)]
    pub id: Option<String>,
    /// Whether any PC is paired with it yet.
    pub paired: bool,
}

/// `http://host:port/wowf/v1/<path>` from what the user typed or mDNS found.
pub fn url(host: &str, path: &str) -> String {
    let mut h = host.trim().trim_end_matches('/').to_string();
    if let Some(rest) = h.strip_prefix("http://") {
        h = rest.to_string();
    }
    let has_port = h.rsplit_once(':').map(|(_, p)| p.parse::<u16>().is_ok()).unwrap_or(false);
    if !has_port {
        h = format!("{h}:{DEFAULT_PORT}");
    }
    format!("http://{h}/wowf/v1/{path}")
}

/// An HTTP client with short timeouts: displays are on the home network.
fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(45))
        .build()
}

/// One request: GET without a body, else POST with the JSON body gzip-compressed.
/// A 401 means the display no longer knows this PC; other errors carry the
/// display's own message when it sent one.
fn call(host: &str, path: &str, body: Option<&Value>, token: Option<&str>) -> Result<Value, PiError> {
    let target = url(host, path);
    let mut req = if body.is_some() { agent().post(&target) } else { agent().get(&target) };
    req = req.set("Content-Type", "application/json");
    if let Some(t) = token {
        req = req.set("Authorization", &format!("Bearer {t}"));
    }
    let result = match body {
        Some(b) => {
            let mut gz = GzEncoder::new(Vec::new(), Compression::default());
            gz.write_all(b.to_string().as_bytes()).map_err(|e| PiError::Refused(e.to_string()))?;
            let bytes = gz.finish().map_err(|e| PiError::Refused(e.to_string()))?;
            req.set("Content-Encoding", "gzip").send_bytes(&bytes)
        }
        None => req.call(),
    };
    match result {
        Ok(resp) => read_json(resp).map_err(PiError::Refused),
        Err(ureq::Error::Status(401, _)) => Err(PiError::Unpaired),
        Err(ureq::Error::Status(code, resp)) => {
            let msg = read_json(resp)
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
                .unwrap_or_else(|| format!("error {code}"));
            Err(PiError::Refused(msg))
        }
        Err(e) => Err(PiError::Offline(e.to_string())),
    }
}

/// Read a reply as JSON, refusing anything over [`MAX_REPLY`] bytes.
fn read_json(resp: ureq::Response) -> Result<Value, String> {
    use std::io::Read;
    let mut buf = Vec::new();
    resp.into_reader().take(MAX_REPLY + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    if buf.len() as u64 > MAX_REPLY {
        return Err("reply too large".into());
    }
    serde_json::from_slice(&buf).map_err(|e| e.to_string())
}

/// Ask who is listening at `host`; an error unless it's a WoW: Forever display.
pub fn hello(host: &str) -> Result<Hello, PiError> {
    let v = call(host, "hello", None, None)?;
    let h: Hello = serde_json::from_value(v).map_err(|_| PiError::Refused("not a WoW: Forever display".into()))?;
    if h.service != "wow-forever" {
        return Err(PiError::Refused("not a WoW: Forever display".into()));
    }
    Ok(h)
}

/// Pair with the code shown on the panel; returns the device token.
pub fn pair(host: &str, code: &str, device: &str) -> Result<String, PiError> {
    let v = call(host, "pair", Some(&json!({"code": code, "device": device})), None)?;
    v.get("token")
        .and_then(|t| t.as_str())
        .map(str::to_string)
        .ok_or_else(|| PiError::Refused("no token in the reply".into()))
}

/// Send the SavedVariables; returns the characters the Pi read.
pub fn sync(host: &str, token: &str, files: &[SavedFile]) -> Result<Vec<String>, PiError> {
    let files: Vec<Value> =
        files.iter().map(|f| json!({"name": f.name, "text": f.text, "mtime": f.mtime})).collect();
    let v = call(host, "sync", Some(&json!({ "files": files })), Some(token))?;
    Ok(v.get("characters")
        .and_then(|c| c.as_array())
        .map(|a| a.iter().filter_map(|n| n.as_str().map(str::to_string)).collect())
        .unwrap_or_default())
}

/// Ask the display to put its pairing card on the panel now (for about two minutes).
pub fn show_code(host: &str) -> Result<u64, PiError> {
    let v = call(host, "show-code", Some(&json!({})), None)?;
    Ok(v.get("seconds").and_then(|s| s.as_u64()).unwrap_or(0))
}

/// Tell the display to forget this PC (its token stops working).
pub fn unpair(host: &str, token: &str) -> Result<(), PiError> {
    call(host, "unpair", Some(&json!({})), Some(token)).map(|_| ())
}

/// Displays on the network that advertise the plugin's receiver.
pub fn discover(timeout: Duration) -> Vec<Found> {
    let mut found: BTreeMap<String, Found> = BTreeMap::new();
    let Ok(daemon) = ServiceDaemon::new() else { return Vec::new() };
    let Ok(rx) = daemon.browse(SERVICE) else { return Vec::new() };
    let deadline = Instant::now() + timeout;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                let name = info.get_hostname().trim_end_matches('.').trim_end_matches(".local").to_string();
                let port = info.get_port();
                let mut addrs: Vec<String> = info.get_addresses().iter().map(|a| a.to_string()).collect();
                addrs.sort_by_key(|a| a.contains(':')); // IPv4 first
                if let Some(addr) = addrs.first() {
                    let host = if addr.contains(':') { format!("[{addr}]:{port}") } else { format!("{addr}:{port}") };
                    found.entry(name.clone()).or_insert(Found { name, host });
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = daemon.shutdown();
    found.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::{hello, url, PiError, MAX_REPLY};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A fake "display" that answers every request with `body`.
    fn serve_once(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            if let Ok((mut sock, _)) = listener.accept() {
                let mut req = [0u8; 2048];
                let _ = sock.read(&mut req);
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = sock.write_all(head.as_bytes());
                let _ = sock.write_all(&body);
            }
        });
        addr
    }

    #[test]
    fn oversized_replies_are_refused() {
        let mut big = b"{\"service\":\"wow-forever\",\"host\":\"".to_vec();
        big.extend(std::iter::repeat(b'x').take(MAX_REPLY as usize + 10));
        big.extend(b"\",\"paired\":false}");
        match hello(&serve_once(big)) {
            Err(PiError::Refused(m)) => assert!(m.contains("too large"), "{m}"),
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn hello_reads_the_install_id_and_tolerates_old_plugins() {
        let new = br#"{"service":"wow-forever","host":"ledpi","id":"0123456789abcdef","paired":true}"#.to_vec();
        assert_eq!(hello(&serve_once(new)).unwrap().id.as_deref(), Some("0123456789abcdef"));
        let old = br#"{"service":"wow-forever","host":"ledpi","paired":true}"#.to_vec();
        assert!(hello(&serve_once(old)).unwrap().id.is_none());
        let other = br#"{"service":"something-else","host":"x","paired":false}"#.to_vec();
        assert!(hello(&serve_once(other)).is_err());
    }

    #[test]
    fn url_adds_the_default_port_and_path() {
        assert_eq!(url("ledpi.local", "hello"), "http://ledpi.local:5771/wowf/v1/hello");
        assert_eq!(url("10.0.0.5:6000/", "sync"), "http://10.0.0.5:6000/wowf/v1/sync");
        assert_eq!(url(" http://10.0.0.5 ", "pair"), "http://10.0.0.5:5771/wowf/v1/pair");
    }
}
