//! `[dmx]`: real stage lights that follow the virtual rig. Settings and names only; the mapping is in
//! `osc-show::dmx` and the output in `osc-app`.

use crate::config::{RigPlacement, RigSlot};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Channels in a DMX universe.
pub const UNIVERSE: usize = 512;
/// The most lights in `dmx.fixtures`.
pub const MAX_LIGHTS: usize = 64;

/// How DMX leaves the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DmxOutput {
    /// A plain USB cable or dongle (Open DMX style): the computer makes the DMX signal itself.
    #[default]
    Usb,
    /// An ENTTEC DMX USB Pro or compatible: the adapter makes the signal.
    UsbPro,
    /// Art-Net over the network.
    Artnet,
    /// sACN (E1.31) over the network.
    Sacn,
}

/// Where a moving head under test points: as you look at the screen, with the light standing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestAim {
    /// Straight up: the middle of its range.
    #[default]
    Up,
    /// Level, away from the screen towards the viewers.
    Front,
    /// Level, to the viewers' left.
    Left,
    /// Level, to the viewers' right.
    Right,
}

/// `[dmx]`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DmxConfig {
    /// Send the show to the lights.
    pub enabled: bool,
    /// How.
    pub output: DmxOutput,
    /// Serial port of the USB adapter (`COM3`). Empty = find it.
    pub port: String,
    /// Address of the network node. Empty = everyone (broadcast / multicast).
    pub host: String,
    /// Network universe. Art-Net counts from 0, sACN from 1 (0 is sent as 1 there).
    pub universe: u16,
    /// Frames per second. 1..=44 (a full universe can't go faster).
    pub fps: f32,
    /// Overall brightness. 0..1.
    pub brightness: f32,
    /// How much of the colours' white part to remove (LEDs look paler than a screen). 0..1.
    pub saturation: f32,
    /// Hold light N (from 1) at steady white and everything else dark, to find it. 0 = off.
    pub test: u16,
    /// Where the light under test points, to check its pan and tilt.
    pub test_aim: TestAim,
    /// The lights.
    pub fixtures: Vec<DmxFixture>,
}

impl Default for DmxConfig {
    fn default() -> Self {
        DmxConfig {
            enabled: false,
            output: DmxOutput::Usb,
            port: String::new(),
            host: String::new(),
            universe: 0,
            fps: 40.0,
            brightness: 1.0,
            saturation: 0.8,
            test: 0,
            test_aim: TestAim::Up,
            fixtures: Vec::new(),
        }
    }
}

/// One real light (`[[dmx.fixtures]]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DmxFixture {
    /// Its name in the panel.
    pub name: String,
    /// The virtual light it acts like. Several lights may follow the same one.
    pub follow: LightId,
    /// First DMX channel, as set on the light. 1..=512.
    pub address: u16,
    /// What each of its channels does, in order.
    pub channels: Vec<Channel>,
    /// Brightness of this light. 0..1.
    pub brightness: f32,
    /// The part of the dimmer channel that dims, 0..=255 (0 is always off). Many small moving heads dim
    /// from 8 to 134 only, and flash by themselves above that.
    pub dimmer_range: [u8; 2],
    /// How far the head can pan in all, degrees.
    pub pan_range: f32,
    /// How far it can tilt in all, degrees.
    pub tilt_range: f32,
    /// Turn the aim, degrees (which way the light faces).
    pub pan_offset: f32,
    /// Lean the aim, degrees.
    pub tilt_offset: f32,
    /// Pan the other way.
    pub invert_pan: bool,
    /// Tilt the other way.
    pub invert_tilt: bool,
    /// Keep pan inside this part of its range. 0..1.
    pub pan_limit: [f32; 2],
    /// Keep tilt inside this part of its range. 0..1.
    pub tilt_limit: [f32; 2],
}

impl Default for DmxFixture {
    fn default() -> Self {
        DmxFixture {
            name: String::new(),
            follow: LightId::default(),
            address: 1,
            channels: vec![Channel::Red, Channel::Green, Channel::Blue],
            brightness: 1.0,
            dimmer_range: [0, 255],
            pan_range: 540.0,
            tilt_range: 270.0,
            pan_offset: 0.0,
            tilt_offset: 0.0,
            invert_pan: false,
            invert_tilt: false,
            pan_limit: [0.0, 1.0],
            tilt_limit: [0.0, 1.0],
        }
    }
}

impl DmxFixture {
    /// The channel after its last one (channels count from 1).
    pub fn end(&self) -> usize {
        usize::from(self.address) + self.channels.len()
    }

    /// Whether it pans or tilts.
    pub fn moves(&self) -> bool {
        self.channels
            .iter()
            .any(|c| matches!(c, Channel::Pan | Channel::Tilt))
    }
}

/// What a DMX channel does. In the settings: `"pan"`, `"red"`, … or a fixed value such as `"255"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Channel {
    /// Pan.
    Pan,
    /// Pan, low byte.
    PanFine,
    /// Tilt.
    Tilt,
    /// Tilt, low byte.
    TiltFine,
    /// Brightness. Without one, the colours are dimmed instead.
    Dimmer,
    /// Red.
    Red,
    /// Green.
    Green,
    /// Blue.
    Blue,
    /// White.
    White,
    /// Amber.
    Amber,
    /// Always this value: 0 for unused, or e.g. a shutter that must be open.
    Fixed(u8),
}

impl Channel {
    /// Every function, with its name in the settings.
    pub const NAMES: [(Channel, &'static str); 10] = [
        (Channel::Pan, "pan"),
        (Channel::PanFine, "pan_fine"),
        (Channel::Tilt, "tilt"),
        (Channel::TiltFine, "tilt_fine"),
        (Channel::Dimmer, "dimmer"),
        (Channel::Red, "red"),
        (Channel::Green, "green"),
        (Channel::Blue, "blue"),
        (Channel::White, "white"),
        (Channel::Amber, "amber"),
    ];
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Channel::Fixed(v) = self {
            return write!(f, "{v}");
        }
        let name = Channel::NAMES.iter().find(|(c, _)| c == self);
        f.write_str(name.map_or("0", |(_, n)| n))
    }
}

impl From<Channel> for String {
    fn from(c: Channel) -> String {
        c.to_string()
    }
}

impl TryFrom<String> for Channel {
    type Error = String;
    fn try_from(s: String) -> Result<Channel, String> {
        if let Ok(v) = s.parse() {
            return Ok(Channel::Fixed(v));
        }
        let known = Channel::NAMES.iter().find(|(_, n)| *n == s);
        known.map(|(c, _)| *c).ok_or_else(|| {
            let names: Vec<&str> = Channel::NAMES.iter().map(|(_, n)| *n).collect();
            format!(
                "unknown DMX channel `{s}` (expected {}, or a fixed value 0..255)",
                names.join(", ")
            )
        })
    }
}

/// Where a virtual light hangs, as you look at the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightPlace {
    /// Main truss.
    Top,
    /// Front truss.
    Front,
    /// Floor.
    Floor,
    /// Left tower.
    Left,
    /// Right tower.
    Right,
}

/// What kind of virtual light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightKind {
    /// Moving-head spotlight.
    Spotlight,
    /// Laser.
    Laser,
    /// Blinder.
    Blinder,
    /// Wash.
    Wash,
}

/// A virtual light a real one can follow: `"floor.spotlight.2"` (counted from the left, towers from the
/// top), or `"strobe"`, the full-screen strobe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum LightId {
    /// The full-screen strobe.
    Strobe,
    /// The `n`th (from 1) of a kind at a place.
    Rig(LightPlace, LightKind, u8),
}

impl Default for LightId {
    fn default() -> Self {
        LightId::Rig(LightPlace::Floor, LightKind::Spotlight, 1)
    }
}

const PLACES: [(LightPlace, &str); 5] = [
    (LightPlace::Top, "top"),
    (LightPlace::Front, "front"),
    (LightPlace::Floor, "floor"),
    (LightPlace::Left, "left"),
    (LightPlace::Right, "right"),
];
const KINDS: [(LightKind, &str); 4] = [
    (LightKind::Spotlight, "spotlight"),
    (LightKind::Laser, "laser"),
    (LightKind::Blinder, "blinder"),
    (LightKind::Wash, "wash"),
];

impl LightId {
    /// Every light of a rig, and the strobe.
    pub fn all(rig: &RigPlacement) -> Vec<LightId> {
        let mut out = Vec::new();
        for (place, _) in PLACES {
            for (kind, _) in KINDS {
                out.extend(
                    (1..=slot_count(rig, place, kind)).map(|n| LightId::Rig(place, kind, n)),
                );
            }
        }
        out.push(LightId::Strobe);
        out
    }

    /// Whether the rig has this light.
    pub fn exists(self, rig: &RigPlacement) -> bool {
        match self {
            LightId::Strobe => true,
            LightId::Rig(place, kind, n) => (1..=slot_count(rig, place, kind)).contains(&n),
        }
    }

    /// For people: `Floor spotlight 2`.
    pub fn label(self) -> String {
        match self {
            LightId::Strobe => "Full-screen strobe".into(),
            id => {
                let s = id.to_string().replace('.', " ");
                s[..1].to_uppercase() + &s[1..]
            }
        }
    }
}

fn slot_count(rig: &RigPlacement, place: LightPlace, kind: LightKind) -> u8 {
    let s: &RigSlot = match place {
        LightPlace::Top => &rig.top,
        LightPlace::Front => &rig.front,
        LightPlace::Floor => &rig.floor,
        LightPlace::Left | LightPlace::Right => &rig.sides,
    };
    match kind {
        LightKind::Spotlight => s.spotlights,
        LightKind::Laser => s.lasers,
        LightKind::Blinder => s.blinders,
        LightKind::Wash => s.washes,
    }
}

impl fmt::Display for LightId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LightId::Strobe => f.write_str("strobe"),
            LightId::Rig(place, kind, n) => {
                let p = PLACES.iter().find(|(p, _)| p == place);
                let k = KINDS.iter().find(|(k, _)| k == kind);
                write!(f, "{}.{}.{n}", p.map_or("", |p| p.1), k.map_or("", |k| k.1))
            }
        }
    }
}

impl From<LightId> for String {
    fn from(id: LightId) -> String {
        id.to_string()
    }
}

impl TryFrom<String> for LightId {
    type Error = String;
    fn try_from(s: String) -> Result<LightId, String> {
        if s == "strobe" {
            return Ok(LightId::Strobe);
        }
        let mut parts = s.split('.');
        let place = parts
            .next()
            .and_then(|p| PLACES.iter().find(|(_, n)| *n == p));
        let kind = parts
            .next()
            .and_then(|k| KINDS.iter().find(|(_, n)| *n == k));
        let n = parts.next().and_then(|n| n.parse().ok()).filter(|&n| n > 0);
        match (place, kind, n, parts.next()) {
            (Some(p), Some(k), Some(n), None) => Ok(LightId::Rig(p.0, k.0, n)),
            _ => Err(format!(
                "unknown virtual light `{s}` (expected e.g. `floor.spotlight.1`, `top.laser.2`, \
                 `left.blinder.1` or `strobe`)"
            )),
        }
    }
}

impl DmxConfig {
    /// Add what is wrong with it to `errs`.
    pub(crate) fn check(&self, errs: &mut Vec<String>) {
        let mut range = |name: String, v: f32, lo: f32, hi: f32| {
            if !(lo..=hi).contains(&v) {
                errs.push(format!("dmx.{name} must be in {lo}..{hi}, is {v}"));
            }
        };
        range("fps".into(), self.fps, 1.0, 44.0);
        range("brightness".into(), self.brightness, 0.0, 1.0);
        range("saturation".into(), self.saturation, 0.0, 1.0);
        for (i, f) in self.fixtures.iter().enumerate() {
            let mut range =
                |key: &str, v, lo, hi| range(format!("fixtures {}: {key}", i + 1), v, lo, hi);
            range("brightness", f.brightness, 0.0, 1.0);
            range("pan_range", f.pan_range, 1.0, 1080.0);
            range("tilt_range", f.tilt_range, 1.0, 720.0);
            range("pan_offset", f.pan_offset, -360.0, 360.0);
            range("tilt_offset", f.tilt_offset, -180.0, 180.0);
            for (key, [lo, hi]) in [("pan_limit", f.pan_limit), ("tilt_limit", f.tilt_limit)] {
                range(key, lo, 0.0, 1.0);
                // The upper end may not be below the lower one.
                range(key, hi, lo.clamp(0.0, 1.0), 1.0);
            }
        }
        for (i, f) in self.fixtures.iter().enumerate() {
            if f.dimmer_range[0] > f.dimmer_range[1] {
                errs.push(format!(
                    "dmx.fixtures {}: dimmer_range is the wrong way round",
                    i + 1
                ));
            }
            if f.address == 0 || f.channels.is_empty() || f.end() > UNIVERSE + 1 {
                errs.push(format!(
                    "dmx.fixtures {}: needs at least one channel, all within 1..{UNIVERSE} (address {}, {} channels)",
                    i + 1,
                    f.address,
                    f.channels.len()
                ));
            }
        }
        if self.fixtures.len() > MAX_LIGHTS {
            errs.push(format!("dmx.fixtures: at most {MAX_LIGHTS} lights"));
        }
        if self.universe > 32767 {
            errs.push("dmx.universe must be in 0..32767".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        let rig = RigPlacement::default();
        let all = LightId::all(&rig);
        assert!(all.len() > 4);
        for id in all {
            assert!(id.exists(&rig));
            assert_eq!(LightId::try_from(id.to_string()), Ok(id));
        }
        for c in Channel::NAMES
            .map(|c| c.0)
            .into_iter()
            .chain([Channel::Fixed(200)])
        {
            assert_eq!(Channel::try_from(c.to_string()), Ok(c));
        }
        for bad in [
            "",
            "floor",
            "floor.spotlight.0",
            "roof.wash.1",
            "top.laser.1.2",
        ] {
            assert!(LightId::try_from(bad.to_owned()).is_err(), "{bad}");
        }
        assert!(Channel::try_from("256".to_owned()).is_err());
        assert_eq!(LightId::default().label(), "Floor spotlight 1");
    }

    #[test]
    fn a_light_must_fit_the_universe() {
        let check = |address, channels| {
            let mut errs = Vec::new();
            let f = DmxFixture {
                address,
                channels: vec![Channel::Dimmer; channels],
                ..DmxFixture::default()
            };
            let c = DmxConfig {
                fixtures: vec![f],
                ..DmxConfig::default()
            };
            c.check(&mut errs);
            errs.is_empty()
        };
        assert!(check(1, 3) && check(512, 1) && check(1, 512));
        assert!(!check(0, 3) && !check(512, 2) && !check(1, 0));
    }
}
