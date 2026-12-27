//! Real stage lights (`[dmx]`): the light show over a USB DMX adapter, Art-Net or sACN.
//!
//! The render thread hands a scene over with `try_send` and never waits (CLAUDE.md rule 3). A `dmx` thread
//! turns it into a universe (`osc_show::dmx`) and sends it at a steady rate, repeating the last one when no
//! new scene came. When the scenes stop, or the app ends, the lights go dark.

use anyhow::{Context, Result, bail};
use osc_core::config::{FlashConfig, RigPlacement};
use osc_core::dmx::{DmxConfig, DmxOutput};
use osc_core::{Config, SceneParams};
use osc_show::dmx::{DmxDesk, Universe};
use serialport::{SerialPort, SerialPortInfo, SerialPortType};
use std::io::Write;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

const RETRY: Duration = Duration::from_secs(3);
/// Go dark when no scene came for this long (the window froze or is minimised).
const STALE: Duration = Duration::from_secs(1);
/// How long leaving the app may wait for the lights to go dark.
const GOODBYE: Duration = Duration::from_millis(700);

const ARTNET_PORT: u16 = 6454;
const SACN_PORT: u16 = 5568;

/// The app is about to end: go dark now.
static QUIT: AtomicBool = AtomicBool::new(false);
/// An output is open, so lights may be on.
static OPEN: AtomicBool = AtomicBool::new(false);

/// Turn the lights off for good, from any thread, and wait (briefly) until they are.
pub fn lights_out() {
    QUIT.store(true, Ordering::SeqCst);
    let t = Instant::now();
    while OPEN.load(Ordering::SeqCst) && t.elapsed() < GOODBYE {
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct Frame {
    scene: SceneParams,
    dmx: DmxConfig,
    rig: RigPlacement,
    flash: FlashConfig,
    strobes: bool,
}

/// The running sender. Dropping it turns the lights off and ends the thread.
pub struct Dmx {
    tx: Option<SyncSender<Frame>>,
    done: Receiver<()>,
    next: Instant,
}

impl Dmx {
    /// Start sending, if DMX is switched on. From then on the thread follows the settings by itself.
    pub fn start(cfg: &DmxConfig) -> Option<Dmx> {
        if !cfg.enabled {
            return None;
        }
        let (tx, rx) = sync_channel(1);
        let (done_tx, done) = sync_channel(1);
        let run = move || {
            run(&rx);
            let _ = done_tx.send(());
        };
        match std::thread::Builder::new().name("dmx".into()).spawn(run) {
            Ok(_) => Some(Dmx {
                tx: Some(tx),
                done,
                next: Instant::now(),
            }),
            Err(e) => {
                errln!("dmx: can't start the thread: {e}");
                None
            }
        }
    }

    /// Hand over this frame if one is due. Never blocks: a busy sender skips it.
    pub fn show(&mut self, scene: &SceneParams, cfg: &Config, strobes: bool) {
        let now = Instant::now();
        if now < self.next {
            return;
        }
        let period = Duration::from_secs_f32(1.0 / cfg.dmx.fps.clamp(1.0, 44.0));
        // Keep the average rate, without catching up after a pause.
        self.next = (self.next + period).max(now);
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(Frame {
                scene: scene.clone(),
                dmx: cfg.dmx.clone(),
                rig: cfg.show.rig,
                flash: cfg.flash.clone(),
                strobes,
            });
        }
    }
}

impl Drop for Dmx {
    fn drop(&mut self) {
        self.tx = None;
        let _ = self.done.recv_timeout(GOODBYE);
    }
}

/// The settings that need the output reopened.
fn route(c: &DmxConfig) -> (bool, DmxOutput, String, String, u16) {
    (
        c.enabled,
        c.output,
        c.port.trim().to_owned(),
        c.host.trim().to_owned(),
        c.universe,
    )
}

/// Send until the other side is dropped, then go dark.
fn run(rx: &Receiver<Frame>) {
    let start = Instant::now();
    let mut desk = DmxDesk::default();
    let mut last_error = String::new();
    // Every (re)connection waits for a fresh frame, so a dropped sender is noticed between attempts.
    let Ok(mut frame) = rx.recv() else { return };
    let mut retry_at = Instant::now();
    let mut out: Option<Box<dyn Output>> = None;
    let mut seen = Instant::now();
    let mut tick = Instant::now();
    let mut fresh = true;
    let mut data = desk.dark(0.0, &frame.dmx);
    loop {
        if QUIT.load(Ordering::SeqCst) {
            let time = start.elapsed().as_secs_f64();
            finish(&mut out, &desk.dark(time, &frame.dmx));
            return;
        }
        let now = Instant::now();
        let time = now.duration_since(start).as_secs_f64();
        if frame.dmx.enabled && now.duration_since(seen) < STALE {
            if fresh {
                data = desk.show(
                    time,
                    &frame.scene,
                    &frame.rig,
                    &frame.flash,
                    frame.strobes,
                    &frame.dmx,
                );
            }
        } else {
            data = desk.dark(time, &frame.dmx);
        }
        if out.is_none() && frame.dmx.enabled && now >= retry_at {
            match open(&frame.dmx) {
                Ok((o, name)) => {
                    outln!("dmx: sending to {name}");
                    last_error.clear();
                    out = Some(o);
                    OPEN.store(true, Ordering::SeqCst);
                }
                Err(e) => report(&mut last_error, &e),
            }
            retry_at = Instant::now() + RETRY;
        }
        if let Some(o) = &mut out
            && let Err(e) = o.send(&data)
        {
            report(&mut last_error, &e);
            out = None;
            OPEN.store(false, Ordering::SeqCst);
            retry_at = Instant::now() + RETRY;
        }
        if !frame.dmx.enabled && out.is_some() {
            // The dark frame just went out: let go of the adapter.
            finish(&mut out, &data);
            outln!("dmx: off");
        }
        // Wait for the next frame, or repeat this one when its time has passed.
        let period = Duration::from_secs_f32(1.0 / frame.dmx.fps.clamp(1.0, 44.0));
        tick = (tick + period).max(Instant::now());
        fresh = false;
        let wait = tick.saturating_duration_since(Instant::now()) + period / 2;
        // Never so long that quitting has to wait.
        let wait = wait.min(Duration::from_millis(100));
        match rx.recv_timeout(wait) {
            Ok(new) => {
                if route(&new.dmx) != route(&frame.dmx) {
                    if out.is_some() {
                        finish(&mut out, &desk.dark(time, &frame.dmx));
                    }
                    last_error.clear();
                    retry_at = Instant::now();
                }
                frame = new;
                seen = Instant::now();
                fresh = true;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                finish(&mut out, &desk.dark(time, &frame.dmx));
                return;
            }
        }
    }
}

/// Print an error once, not at every attempt.
fn report(last: &mut String, e: &anyhow::Error) {
    let e = format!("{e:#}");
    if e != *last {
        errln!("dmx: {e}; retrying");
        *last = e;
    }
}

/// Send the dark universe (a few times, in case one gets lost) and close.
fn finish(out: &mut Option<Box<dyn Output>>, dark: &Universe) {
    if let Some(mut o) = out.take() {
        for _ in 0..3 {
            let _ = o.send(dark);
        }
        o.end(dark);
        OPEN.store(false, Ordering::SeqCst);
    }
}

/// Somewhere to send universes.
trait Output {
    fn send(&mut self, data: &Universe) -> Result<()>;
    /// Say goodbye, if the protocol has a way to.
    fn end(&mut self, _dark: &Universe) {}
}

fn open(cfg: &DmxConfig) -> Result<(Box<dyn Output>, String)> {
    Ok(match cfg.output {
        DmxOutput::Usb | DmxOutput::UsbPro => {
            let name = match cfg.port.trim() {
                "" => find_port(&serialport::available_ports().unwrap_or_default())?,
                p => p.to_owned(),
            };
            let pro = cfg.output == DmxOutput::UsbPro;
            let port = serialport::new(&name, 250_000)
                .stop_bits(serialport::StopBits::Two)
                .timeout(Duration::from_millis(500))
                .open()
                .with_context(|| format!("can't open {name} ({})", ports_text()))?;
            let o: Box<dyn Output> = if pro {
                Box::new(UsbPro { port })
            } else {
                Box::new(OpenUsb::new(port))
            };
            (o, name)
        }
        DmxOutput::Artnet => {
            let to = or(cfg.host.trim(), "255.255.255.255");
            let socket = udp(&to, ARTNET_PORT)?;
            let o = ArtNet {
                socket,
                universe: cfg.universe,
                sequence: 0,
            };
            (
                Box::new(o),
                format!("Art-Net {to}, universe {}", cfg.universe),
            )
        }
        DmxOutput::Sacn => {
            let universe = cfg.universe.max(1);
            let [hi, lo] = universe.to_be_bytes();
            let to = or(cfg.host.trim(), &format!("239.255.{hi}.{lo}"));
            let socket = udp(&to, SACN_PORT)?;
            let o = Sacn {
                socket,
                universe,
                sequence: 0,
            };
            (Box::new(o), format!("sACN {to}, universe {universe}"))
        }
    })
}

fn or(s: &str, default: &str) -> String {
    if s.is_empty() { default } else { s }.to_owned()
}

fn udp(host: &str, port: u16) -> Result<UdpSocket> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_broadcast(true)?;
    // `host:port` is accepted too.
    let r = if host.contains(':') {
        socket.connect(host)
    } else {
        socket.connect((host, port))
    };
    r.with_context(|| format!("can't reach {host}"))?;
    Ok(socket)
}

// ------------------------------------------------------------------------------------------ USB

/// USB chips found in DMX adapters, likeliest first: FTDI, then CH340.
const CHIPS: [u16; 2] = [0x0403, 0x1A86];

/// The serial port that looks most like a DMX adapter.
fn find_port(ports: &[SerialPortInfo]) -> Result<String> {
    let vid = |p: &SerialPortInfo| match &p.port_type {
        SerialPortType::UsbPort(u) => Some(u.vid),
        _ => None,
    };
    let found = CHIPS
        .iter()
        .find_map(|c| ports.iter().find(|p| vid(p) == Some(*c)));
    match found {
        Some(p) => Ok(p.port_name.clone()),
        None => bail!(
            "no USB DMX adapter found ({}). Is its driver installed? You can also pick the port yourself",
            ports_text()
        ),
    }
}

/// The serial ports of this computer, for the panel's list.
pub fn port_names() -> Vec<String> {
    let ports = serialport::available_ports().unwrap_or_default();
    ports.into_iter().map(|p| p.port_name).collect()
}

fn ports_text() -> String {
    let names = port_names();
    if names.is_empty() {
        "this computer has no serial ports".into()
    } else {
        format!("serial ports: {}", names.join(", "))
    }
}

/// A break and start code 0, then the channels, at 250 000 baud with two stop bits.
struct OpenUsb {
    port: Box<dyn SerialPort>,
    /// When the frame before this one has surely left the adapter.
    free: Instant,
}

impl OpenUsb {
    /// 513 slots of 11 bits at 4 µs, and time for the driver and the adapter to pass them on: a break that
    /// comes too early cuts the frame off, and the lights may jump.
    const FRAME: Duration = Duration::from_micros(513 * 44 + 4000);

    fn new(port: Box<dyn SerialPort>) -> OpenUsb {
        OpenUsb {
            port,
            free: Instant::now(),
        }
    }
}

impl Output for OpenUsb {
    fn send(&mut self, data: &Universe) -> Result<()> {
        let lost = "lost the USB adapter";
        std::thread::sleep(self.free.saturating_duration_since(Instant::now()));
        // The break needs 88 µs at least, the pause after it 8 µs; longer does no harm.
        self.port.set_break().context(lost)?;
        std::thread::sleep(Duration::from_micros(200));
        self.port.clear_break().context(lost)?;
        std::thread::sleep(Duration::from_micros(20));
        let mut slots = [0; 513];
        slots[1..].copy_from_slice(data);
        self.free = Instant::now() + Self::FRAME;
        self.port.write_all(&slots).context(lost)
    }

    fn end(&mut self, _dark: &Universe) {
        // Let the last frame out before the port closes.
        std::thread::sleep(self.free.saturating_duration_since(Instant::now()));
    }
}

/// ENTTEC DMX USB Pro: "send DMX" messages; the adapter does the timing and repeats the last one.
struct UsbPro {
    port: Box<dyn SerialPort>,
}

fn pro_message(data: &Universe) -> Vec<u8> {
    let [lo, hi] = 513u16.to_le_bytes();
    let mut m = vec![0x7E, 6, lo, hi, 0];
    m.extend_from_slice(data);
    m.push(0xE7);
    m
}

impl Output for UsbPro {
    fn send(&mut self, data: &Universe) -> Result<()> {
        let sent = self.port.write_all(&pro_message(data));
        sent.context("lost the USB adapter")
    }

    fn end(&mut self, _dark: &Universe) {
        let _ = self.port.flush();
    }
}

// -------------------------------------------------------------------------------------- network

struct ArtNet {
    socket: UdpSocket,
    universe: u16,
    sequence: u8,
}

/// An ArtDmx packet. `sequence` counts 1..=255 (0 would switch the ordering off).
fn artnet_packet(universe: u16, sequence: u8, data: &Universe) -> Vec<u8> {
    let mut p = b"Art-Net\0".to_vec();
    let [sub, net] = universe.to_le_bytes();
    let [hi, lo] = (data.len() as u16).to_be_bytes();
    // OpDmx (little-endian), protocol 14, sequence, physical port, address, length.
    p.extend([0x00, 0x50, 0, 14, sequence, 0, sub, net, hi, lo]);
    p.extend_from_slice(data);
    p
}

impl Output for ArtNet {
    fn send(&mut self, data: &Universe) -> Result<()> {
        self.sequence = self.sequence % 255 + 1;
        // One lost packet doesn't matter, nor does a node that is still starting up.
        let _ = self
            .socket
            .send(&artnet_packet(self.universe, self.sequence, data));
        Ok(())
    }
}

struct Sacn {
    socket: UdpSocket,
    universe: u16,
    sequence: u8,
}

/// An E1.31 data packet. `last` = the stream ends here.
fn sacn_packet(universe: u16, sequence: u8, last: bool, data: &Universe) -> Vec<u8> {
    /// The PDU flags (7) and the length from `from` to the end of the 638-byte packet.
    fn length(from: u16) -> [u8; 2] {
        (0x7000 | (638 - from)).to_be_bytes()
    }
    let mut p = Vec::with_capacity(638);
    // Root layer: preamble, identifier, vector 4, and this app's fixed id.
    p.extend([0x00, 0x10, 0x00, 0x00]);
    p.extend(b"ASC-E1.17\0\0\0");
    p.extend(length(16));
    p.extend([0, 0, 0, 4]);
    p.extend(b"\x6f\x73\x63\x69\x6c\x69\x4c\x69\x8e\x72\x64\x6d\x78\x6f\x75\x74");
    // Framing layer: vector 2, source name, priority 100, no sync, sequence, options, universe.
    p.extend(length(38));
    p.extend([0, 0, 0, 2]);
    let mut name = [0; 64];
    name[..11].copy_from_slice(b"oscililiser");
    p.extend(name);
    p.extend([100, 0, 0, sequence, if last { 0x40 } else { 0 }]);
    p.extend(universe.to_be_bytes());
    // DMP layer: 513 one-byte values from address 0, the first being the start code.
    p.extend(length(115));
    p.extend([0x02, 0xA1, 0, 0, 0, 1]);
    p.extend(513u16.to_be_bytes());
    p.push(0);
    p.extend_from_slice(data);
    p
}

impl Sacn {
    fn packet(&mut self, last: bool, data: &Universe) {
        self.sequence = self.sequence.wrapping_add(1);
        let p = sacn_packet(self.universe, self.sequence, last, data);
        let _ = self.socket.send(&p);
    }
}

impl Output for Sacn {
    fn send(&mut self, data: &Universe) -> Result<()> {
        self.packet(false, data);
        Ok(())
    }

    fn end(&mut self, dark: &Universe) {
        for _ in 0..3 {
            self.packet(true, dark);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osc_core::dmx::{Channel, DmxFixture, LightId};
    use serialport::UsbPortInfo;

    /// One light on channel 5 that follows the strobe, sent to a receiver on this computer.
    fn config(output: DmxOutput, receiver: &UdpSocket) -> Config {
        let mut c: Config = toml::from_str(osc_core::config::DEFAULT_TOML).unwrap();
        c.dmx.enabled = true;
        c.dmx.output = output;
        c.dmx.host = receiver.local_addr().unwrap().to_string();
        c.dmx.universe = 3;
        c.dmx.fixtures = vec![DmxFixture {
            follow: LightId::Strobe,
            address: 5,
            channels: vec![Channel::Dimmer, Channel::Red],
            ..DmxFixture::default()
        }];
        c
    }

    fn receiver() -> UdpSocket {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s
    }

    fn receive(s: &UdpSocket) -> Vec<u8> {
        let mut buf = [0; 1024];
        let n = s.recv(&mut buf).expect("a packet");
        buf[..n].to_vec()
    }

    fn lit() -> SceneParams {
        let mut s = SceneParams::default();
        s.strobe.level = 1.0;
        s.strobe.color = [1.0, 0.0, 0.0];
        s
    }

    #[test]
    fn artnet_shows_the_scene_and_goes_dark_when_dropped() {
        let node = receiver();
        let c = config(DmxOutput::Artnet, &node);
        let mut dmx = Dmx::start(&c.dmx).unwrap();
        dmx.show(&lit(), &c, true);
        let p = receive(&node);
        assert_eq!(&p[..8], b"Art-Net\0");
        assert_eq!(p[8..18], [0, 0x50, 0, 14, 1, 0, 3, 0, 2, 0]);
        assert_eq!(p.len(), 18 + 512);
        assert_eq!(p[18 + 3..18 + 7], [0, 255, 255, 0]);
        // Repeated without new scenes, then dark by itself when they stop for good.
        assert_eq!(receive(&node)[18 + 4], 255);
        let t = Instant::now();
        while receive(&node)[18 + 4] != 0 {
            assert!(t.elapsed() < Duration::from_secs(3));
        }
        assert!(t.elapsed() > Duration::from_millis(500));
        // Lit again; dropping it leaves the lights dark.
        dmx.show(&lit(), &c, true);
        while receive(&node)[18 + 4] == 0 {}
        drop(dmx);
        node.set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        let mut last = 255;
        let mut buf = [0; 1024];
        while node.recv(&mut buf).is_ok() {
            last = buf[18 + 4];
        }
        assert_eq!(last, 0);
    }

    #[test]
    fn sacn_shows_the_scene_and_ends_the_stream() {
        let node = receiver();
        let mut c = config(DmxOutput::Sacn, &node);
        let mut dmx = Dmx::start(&c.dmx).unwrap();
        dmx.show(&lit(), &c, true);
        let p = receive(&node);
        assert_eq!(p.len(), 638);
        assert_eq!(&p[4..16], b"ASC-E1.17\0\0\0");
        // Flags and lengths of the three layers, as in E1.31 table 4-1.
        assert_eq!(
            (&p[16..18], &p[38..40]),
            (&[0x72, 0x6E][..], &[0x72, 0x58][..])
        );
        assert_eq!(p[115..125], [0x72, 0x0B, 0x02, 0xA1, 0, 0, 0, 1, 2, 1]);
        assert_eq!((p[108], &p[113..115]), (100, &[0, 3][..]));
        // Start code 0, then the channels: light on 5 and 6.
        assert_eq!(p[125..133], [0, 0, 0, 0, 0, 255, 255, 0]);
        // Switched off in the settings: dark, and the stream is closed.
        c.dmx.enabled = false;
        std::thread::sleep(Duration::from_millis(60));
        dmx.show(&SceneParams::default(), &c, true);
        let t = Instant::now();
        loop {
            let p = receive(&node);
            if p[112] == 0x40 {
                assert_eq!(p[130], 0);
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(3));
        }
    }

    #[test]
    fn usb_adapters_are_found_by_their_chip() {
        let port = |name: &str, vid: Option<u16>| SerialPortInfo {
            port_name: name.into(),
            port_type: match vid {
                Some(vid) => SerialPortType::UsbPort(UsbPortInfo {
                    vid,
                    pid: 1,
                    serial_number: None,
                    manufacturer: None,
                    product: None,
                }),
                None => SerialPortType::Unknown,
            },
        };
        let mut ports = vec![port("COM1", None), port("COM4", Some(0x1A86))];
        assert_eq!(find_port(&ports).unwrap(), "COM4");
        ports.push(port("COM7", Some(0x0403)));
        assert_eq!(find_port(&ports).unwrap(), "COM7");
        assert!(find_port(&ports[..1]).is_err());
    }

    /// The bytes that reach a serial adapter, through a pseudo-terminal.
    #[cfg(target_os = "linux")]
    #[test]
    fn usb_sends_a_start_code_and_every_channel() {
        use serialport::TTYPort;
        use std::io::Read;
        let mut data = [0; 512];
        data[0] = 17;
        data[511] = 99;
        for pro in [false, true] {
            let (mut far, near) = TTYPort::pair().unwrap();
            far.set_timeout(Duration::from_secs(2)).unwrap();
            let port: Box<dyn SerialPort> = Box::new(near);
            let mut o: Box<dyn Output> = if pro {
                Box::new(UsbPro { port })
            } else {
                Box::new(OpenUsb::new(port))
            };
            let t = Instant::now();
            for _ in 0..3 {
                o.send(&data).unwrap();
            }
            if !pro {
                // Never faster than the wire: 22.6 ms a frame.
                assert!(t.elapsed() > Duration::from_millis(45));
            }
            let mut buf = vec![0; if pro { 518 } else { 513 }];
            far.read_exact(&mut buf).unwrap();
            if pro {
                assert_eq!(buf[..6], [0x7E, 6, 1, 2, 0, 17]);
                assert_eq!(buf[516..], [99, 0xE7]);
            } else {
                assert_eq!((buf[0], buf[1], buf[512]), (0, 17, 99));
            }
        }
    }
}
