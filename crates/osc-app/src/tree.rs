//! Twinkly lights on the local network (`[tree]`): the light show, live on a real Christmas tree.
//!
//! The render thread hands a scene over with `try_send` and never waits (CLAUDE.md rule 3). A `tree`
//! thread turns it into LED colours (`osc_show::tree`) and sends them. The protocol is the unofficial one
//! at <https://xled-docs.readthedocs.io>: log in over HTTP, switch to `rt` mode, then stream frames to
//! UDP port 7777. When the frames stop, the tree goes back to its own effect by itself.

use anyhow::{Context, Result, ensure};
use osc_core::SceneParams;
use osc_core::config::TreeConfig;
use std::net::{IpAddr, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

const DISCOVERY_PORT: u16 = 5555;
const FRAME_PORT: u16 = 7777;
/// Largest piece of a frame in one datagram (protocol version 3).
const FRAGMENT: usize = 900;
const RETRY: Duration = Duration::from_secs(5);
/// How often to check that the tree still accepts our frames.
const CHECK: Duration = Duration::from_secs(10);

type Frame = (SceneParams, TreeConfig);

/// The running tree sender. Dropping it ends the thread.
pub struct Tree {
    tx: SyncSender<Frame>,
    next: Instant,
}

impl Tree {
    /// Start sending, if the tree is switched on.
    pub fn start(cfg: &TreeConfig) -> Option<Tree> {
        if !cfg.enabled {
            return None;
        }
        let (tx, rx) = sync_channel(1);
        let host = cfg.host.trim().to_owned();
        match std::thread::Builder::new()
            .name("tree".into())
            .spawn(move || run(&host, &rx))
        {
            Ok(_) => Some(Tree {
                tx,
                next: Instant::now(),
            }),
            Err(e) => {
                errln!("tree: can't start the thread: {e}");
                None
            }
        }
    }

    /// Hand over this frame if one is due. Never blocks: a busy tree skips it.
    pub fn show(&mut self, scene: &SceneParams, cfg: &TreeConfig) {
        let now = Instant::now();
        if now < self.next {
            return;
        }
        let period = Duration::from_secs_f32(1.0 / cfg.fps.clamp(1.0, 60.0));
        // Keep the average rate, without catching up after a pause.
        self.next = (self.next + period).max(now);
        let _ = self.tx.try_send((scene.clone(), cfg.clone()));
    }
}

/// Connect, stream, reconnect, until the sender side is dropped.
fn run(host: &str, rx: &Receiver<Frame>) {
    let mut last_error = String::new();
    // Every connection starts with a fresh frame, so a dropped sender is noticed between attempts.
    while rx.recv().is_ok() {
        let result = find(host).and_then(|h| Device::connect(&h, FRAME_PORT));
        let error = match result {
            Ok(device) => {
                outln!(
                    "tree: connected, {} LEDs, {}",
                    device.leds.len(),
                    if device.mapped {
                        "using the app's mapping"
                    } else {
                        "not mapped (assuming a spiral)"
                    }
                );
                last_error.clear();
                match device.stream(rx) {
                    Ok(()) => return,
                    Err(e) => format!("{e:#}"),
                }
            }
            Err(e) => format!("{e:#}"),
        };
        if error != last_error {
            errln!("tree: {error}; retrying");
            last_error = error;
        }
        std::thread::sleep(RETRY);
        // Drop the frame that went stale meanwhile.
        let _ = rx.try_recv();
    }
}

/// The configured address, or the first Twinkly device that answers a broadcast.
fn find(host: &str) -> Result<String> {
    if !host.is_empty() {
        return Ok(host.to_owned());
    }
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_broadcast(true)?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    socket.send_to(b"\x01discover", ("255.255.255.255", DISCOVERY_PORT))?;
    let (_, from) = socket
        .recv_from(&mut [0; 256])
        .context("no Twinkly lights found; set tree.host to their IP address")?;
    Ok(from.ip().to_string())
}

/// A logged-in device in real-time mode.
struct Device {
    api: Api,
    socket: UdpSocket,
    token: Vec<u8>,
    /// Bytes per LED: 3 (RGB) or 4 (WRGB).
    bytes: usize,
    /// Firmware before 2.4.14 takes a frame as one datagram.
    whole_frames: bool,
    leds: Vec<[f32; 3]>,
    mapped: bool,
}

impl Device {
    fn connect(host: &str, port: u16) -> Result<Device> {
        let mut api = Api::new(host);
        let info = api.get("gestalt").context("can't reach the lights")?;
        let count = info["number_of_led"]
            .as_u64()
            .filter(|n| (1..=5000).contains(n))
            .context("no LED count in the reply; is this a Twinkly device?")?
            as usize;
        let bytes = if info["bytes_per_led"].as_u64() == Some(4) || info["led_profile"] == "RGBW" {
            4
        } else {
            3
        };
        let version = api.get("fw/version")?;
        let version = version["version"].as_str().unwrap_or_default().to_owned();

        // The challenge only lets a client check the device, which we don't need.
        let login = api.post(
            "login",
            serde_json::json!({ "challenge": "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=" }),
        )?;
        let token = login["authentication_token"]
            .as_str()
            .context("no token in the login reply")?;
        api.token = token.to_owned();
        api.post(
            "verify",
            serde_json::json!({ "challenge-response": login["challenge-response"] }),
        )?;

        let layout = api.get("led/layout/full").unwrap_or_default();
        let raw = positions(&layout);
        let mapped = raw.len() == count && layout["source"] != "linear";
        let leds = if mapped {
            osc_show::tree::normalise(&raw)
        } else {
            osc_show::tree::spiral(count)
        };
        api.post("led/mode", serde_json::json!({ "mode": "rt" }))?;

        let ip: IpAddr = (host.split(':').next().unwrap_or(host), 80)
            .to_socket_addrs()?
            .find(|a| a.is_ipv4())
            .context("the lights have no IPv4 address")?
            .ip();
        let socket = UdpSocket::bind("0.0.0.0:0")?;
        socket.connect((ip, port))?;
        Ok(Device {
            token: base64(token).context("bad token")?,
            api,
            socket,
            bytes,
            whole_frames: before_2_4_14(&version),
            leds,
            mapped,
        })
    }

    /// Send every frame that arrives. `Ok` when the sender side is dropped, an error to reconnect.
    fn stream(self, rx: &Receiver<Frame>) -> Result<()> {
        // The HTTP check runs on its own thread, so frames keep flowing.
        let (lost_tx, lost_rx) = std::sync::mpsc::channel();
        let (_alive, ended) = std::sync::mpsc::channel::<()>();
        let api = self.api.clone();
        std::thread::Builder::new()
            .name("tree-check".into())
            .spawn(move || {
                use std::sync::mpsc::RecvTimeoutError::Timeout;
                while ended.recv_timeout(CHECK) == Err(Timeout) {
                    let mode = api.get("led/mode");
                    if !mode.is_ok_and(|m| m["mode"] == "rt") {
                        let _ = lost_tx.send(());
                        return;
                    }
                }
            })?;
        while let Ok((scene, cfg)) = rx.recv() {
            ensure!(
                lost_rx.try_recv().is_err(),
                "lost the connection (or another app took over)"
            );
            self.send(&osc_show::tree::colours(&scene, &self.leds, &cfg));
        }
        Ok(())
    }

    fn send(&self, colours: &[[u8; 3]]) {
        let mut frame = Vec::with_capacity(colours.len() * self.bytes);
        for c in colours {
            if self.bytes == 4 {
                frame.push(0);
            }
            frame.extend_from_slice(c);
        }
        let size = if self.whole_frames {
            frame.len()
        } else {
            FRAGMENT
        };
        for (i, part) in frame.chunks(size).enumerate() {
            let mut packet = Vec::with_capacity(12 + part.len());
            packet.push(if self.whole_frames { 2 } else { 3 });
            packet.extend_from_slice(&self.token);
            if self.whole_frames {
                packet.push(0);
            } else {
                packet.extend_from_slice(&[0, 0, i as u8]);
            }
            packet.extend_from_slice(part);
            // A lost frame doesn't matter; the check notices a lost tree.
            let _ = self.socket.send(&packet);
        }
    }
}

/// The device's HTTP API.
#[derive(Clone)]
struct Api {
    agent: ureq::Agent,
    base: String,
    token: String,
}

impl Api {
    fn new(host: &str) -> Api {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            // A device on the local network: never through a proxy. It closes every connection.
            .proxy(None)
            .max_idle_connections(0)
            .build()
            .into();
        Api {
            agent,
            base: format!("http://{host}/xled/v1/"),
            token: String::new(),
        }
    }

    fn get(&self, path: &str) -> Result<serde_json::Value> {
        let reply = self
            .agent
            .get(format!("{}{path}", self.base))
            .header("X-Auth-Token", &self.token)
            .call();
        Self::check(path, reply)
    }

    fn post(&self, path: &str, body: serde_json::Value) -> Result<serde_json::Value> {
        let reply = self
            .agent
            .post(format!("{}{path}", self.base))
            .header("X-Auth-Token", &self.token)
            .content_type("application/json")
            // Compact, as the Twinkly app sends it (`send_json` pretty-prints).
            .send(body.to_string());
        Self::check(path, reply)
    }

    fn check(
        path: &str,
        reply: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<serde_json::Value> {
        let v: serde_json::Value = reply
            .and_then(|mut r| r.body_mut().read_json())
            .with_context(|| format!("{path} failed"))?;
        ensure!(v["code"] == 1000, "{path} refused: code {}", v["code"]);
        Ok(v)
    }
}

/// The mapped LED positions (empty if any is missing).
fn positions(layout: &serde_json::Value) -> Vec<[f32; 3]> {
    let axis = |p: &serde_json::Value, a: &str| p[a].as_f64().map(|v| v as f32);
    layout["coordinates"]
        .as_array()
        .and_then(|c| {
            c.iter()
                .map(|p| Some([axis(p, "x")?, axis(p, "y")?, axis(p, "z").unwrap_or(0.0)]))
                .collect()
        })
        .unwrap_or_default()
}

/// Whether a firmware version is older than 2.4.14 (unknown versions count as new).
fn before_2_4_14(version: &str) -> bool {
    let parts: Vec<u32> = version.split('.').map_while(|p| p.parse().ok()).collect();
    parts.len() == 3 && parts < vec![2, 4, 14]
}

/// Decode standard base64.
fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for b in text.trim_end_matches('=').bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    /// A pretend 400-LED tree: answers `requests` HTTP requests, then returns what it was asked.
    fn fake_tree(listener: TcpListener, requests: usize) -> Vec<String> {
        let mut seen = Vec::new();
        for _ in 0..requests {
            let (mut s, _) = listener.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut line, mut len, mut token) = (String::new(), 0, String::new());
            r.read_line(&mut line).unwrap();
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                let h = h.trim().to_ascii_lowercase();
                if h.is_empty() {
                    break;
                }
                assert!(!h.starts_with("transfer-encoding"), "chunked body");
                if let Some(v) = h.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                if let Some(v) = h.strip_prefix("x-auth-token:") {
                    token = v.trim().to_owned();
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            let path = line.split(' ').nth(1).unwrap().to_owned();
            let reply = match path.as_str() {
                "/xled/v1/gestalt" => {
                    r#"{"number_of_led":400,"bytes_per_led":3,"led_profile":"RGB","code":1000}"#
                }
                "/xled/v1/fw/version" => r#"{"version":"2.8.18","code":1000}"#,
                "/xled/v1/login" => {
                    r#"{"authentication_token":"5jPe+ONhwUY=","challenge-response":"8d87","code":1000}"#
                }
                "/xled/v1/led/layout/full" => {
                    r#"{"source":"3d","coordinates":[{"x":0,"y":0,"z":0}],"code":1000}"#
                }
                _ => r#"{"code":1000}"#,
            };
            write!(
                s,
                "HTTP/1.1 200 Ok\r\nConnection: close\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
            seen.push(format!(
                "{path} {} {}",
                !token.is_empty(),
                String::from_utf8(body).unwrap()
            ));
        }
        seen
    }

    #[test]
    fn logs_in_and_streams_frames() {
        let http = TcpListener::bind("127.0.0.1:0").unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        udp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let host = http.local_addr().unwrap().to_string();
        let server = std::thread::spawn(move || fake_tree(http, 6));
        let device = Device::connect(&host, udp.local_addr().unwrap().port()).unwrap();
        let seen = server.join().unwrap();
        assert_eq!(
            seen[3],
            r#"/xled/v1/verify true {"challenge-response":"8d87"}"#
        );
        assert_eq!(seen[5], r#"/xled/v1/led/mode true {"mode":"rt"}"#);
        // One coordinate for 400 LEDs: not usable, so the spiral.
        assert!(!device.mapped);
        assert_eq!(device.leds.len(), 400);

        // 1200 bytes: fragments of 900 and 300, each with the 12-byte header.
        let colours: Vec<[u8; 3]> = (0..400).map(|i| [i as u8, 1, 2]).collect();
        device.send(&colours);
        let mut buf = [0; 2048];
        let mut frame = Vec::new();
        for (i, len) in [(0, 912), (1, 312)] {
            assert_eq!(udp.recv(&mut buf).unwrap(), len);
            assert_eq!(
                buf[..12],
                [3, 0xe6, 0x33, 0xde, 0xf8, 0xe3, 0x61, 0xc1, 0x46, 0, 0, i]
            );
            frame.extend_from_slice(&buf[12..len]);
        }
        assert_eq!(frame, colours.concat());
    }

    #[test]
    fn firmware_versions() {
        assert!(before_2_4_14("2.4.6"));
        assert!(!before_2_4_14("2.4.14"));
        assert!(!before_2_4_14("2.8.18"));
        assert!(!before_2_4_14(""));
    }
}
