//! Game controllers in the Cathedral.
//!
//! The sticks walk and look, by how far they are pushed; the buttons do what keys do ([`command`]). Everything
//! but [`Pads`], which asks Windows, is plain arithmetic.

use crate::cathedral::Command;
use osc_cathedral::{Sticks, WalkInput, WalkMode};
use osc_core::config::CathedralConfig;
#[cfg(windows)]
use osc_core::config::RadioMode;

/// What the buttons do (printed with the keys).
pub const HELP: &str = "\
  controller: left stick walk (click: run) · right stick look · A jump · right trigger run
  Y walk / fly, as an FPV drone: left stick throttle and turn · right stick lean · right trigger boost
    or, with that off (control panel): sticks as in walking · A up · B down
  X neon skeleton · left trigger building whole / broken / auto · LB RB world · Menu tour · View frames per second
  D-pad down strobe on / off · up 3D · left right 3D strength · right stick click reactive worlds
  (PlayStation: A is cross, B circle, X square, Y triangle)
  RC radio: raise the throttle from the bottom to take off · V lands · right stick walks, left stick turns";

/// A stick this near its middle is let go; this far out it is all the way.
const DEAD: f32 = 0.15;
const FULL: f32 = 0.95;
/// A radio's throttle this low is off, and this high takes off.
const THROTTLE: (f32, f32) = (0.03, 0.1);
/// The same as [`DEAD`] for one direction of a drone's stick, which must not wake the other.
const DRONE_DEAD: f32 = 0.1;
/// Turning with the stick all the way over, at `controller_sensitivity` 1. Radians per second, across and up.
const TURN: [f32; 2] = [3.0, 2.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Button {
    /// The four on the right, by place: A / cross, B / circle, X / square, Y / triangle.
    South,
    East,
    West,
    North,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    /// View or share, Menu or options.
    Select,
    Start,
    LeftStick,
    RightStick,
    Up,
    Down,
    Left,
    Right,
}

/// A controller as it is now, and the buttons pressed since the last look at it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pad {
    /// Is there one?
    pub there: bool,
    /// It is an RC radio: then only this and `there` count.
    pub radio: Option<Radio>,
    /// Right and up are positive, −1..1.
    pub left: [f32; 2],
    pub right: [f32; 2],
    pub south: bool,
    pub east: bool,
    pub right_trigger: bool,
    pub pressed: Vec<Button>,
}

/// An RC radio's sticks.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Radio {
    /// −1..1; right and forward are positive.
    pub roll: f32,
    pub pitch: f32,
    pub yaw: f32,
    /// 0..1.
    pub throttle: f32,
}

impl Radio {
    /// From its first channels (−1..1, None: not heard of yet) in the order of
    /// [`CathedralConfig::radio_channels`].
    #[cfg_attr(not(windows), allow(dead_code))]
    fn new(channels: &[Option<f32>], order: &str) -> Radio {
        let mut radio = Radio::default();
        for (c, x) in order.chars().zip(channels) {
            let Some(x) = x.filter(|x| x.is_finite()) else {
                continue;
            };
            let x = if c.is_ascii_lowercase() { -x } else { x };
            match c.to_ascii_uppercase() {
                'A' => radio.roll = x,
                'E' => radio.pitch = x,
                'R' => radio.yaw = x,
                _ => radio.throttle = ((x + 1.0) * 0.5).clamp(0.0, 1.0),
            }
        }
        radio
    }

    fn all(&self) -> [f32; 4] {
        [self.roll, self.pitch, self.yaw, self.throttle]
    }
}

/// Is a controller an RC radio? By its USB maker and product, its name, and whether anything knows it as a
/// game controller.
#[cfg_attr(not(windows), allow(dead_code))]
fn is_radio(ids: (u16, u16), name: &str, known_pad: bool) -> bool {
    // All that run OpenTX or EdgeTX.
    if ids == (0x1209, 0x4f54) {
        return true;
    }
    let name = name.to_lowercase();
    let makes = [
        "opentx",
        "edgetx",
        "radiomaster",
        "jumper",
        "frsky",
        "taranis",
        "flysky",
        "spektrum",
        "betafpv",
        "tango",
        "iflight",
        "commando",
    ];
    !known_pad || makes.iter().any(|m| name.contains(m))
}

/// The key command a button stands for.
pub fn command(button: Button) -> Option<Command> {
    Some(match button {
        Button::North => Command::Fly,
        Button::West => Command::Skeleton,
        Button::LeftTrigger => Command::Whole,
        Button::LeftShoulder => Command::NextWorld(-1),
        Button::RightShoulder => Command::NextWorld(1),
        Button::Start => Command::Tour,
        Button::Select => Command::Fps,
        Button::RightStick => Command::Reactive,
        Button::Up => Command::Stereo,
        Button::Down => Command::Strobe,
        Button::Left => Command::Depth(-1),
        Button::Right => Command::Depth(1),
        Button::South | Button::East | Button::LeftStick => return None,
    })
}

/// A stick without its play: 0 in the middle, length 1 at the rim, the same in every direction.
fn stick(v: [f32; 2]) -> [f32; 2] {
    let len = v[0].hypot(v[1]);
    if !len.is_finite() || len <= DEAD {
        return [0.0; 2];
    }
    let far = ((len - DEAD) / (FULL - DEAD)).min(1.0);
    v.map(|x| x / len * far)
}

/// One direction of a drone's stick.
fn lever(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    ((x.abs() - DRONE_DEAD) / (FULL - DRONE_DEAD)).clamp(0.0, 1.0) * x.signum()
}

/// The controller as a drone's: throttle and heading on the left, lean on the right ("mode 2").
fn sticks(pad: &Pad) -> Sticks {
    let s = Sticks {
        // The stick springs back to the middle, so that is off, and so is everything below it.
        throttle: lever(pad.left[1]).max(0.0),
        yaw: lever(pad.left[0]),
        pitch: lever(pad.right[1]),
        roll: lever(pad.right[0]),
        boost: pad.right_trigger,
        awake: false,
    };
    Sticks {
        awake: [s.throttle, s.yaw, s.pitch, s.roll] != [0.0; 4],
        ..s
    }
}

/// Turns what the controller does into walking.
#[derive(Debug, Default)]
pub struct Legs {
    /// Running since a click of the left stick, until it is let go.
    sprint: bool,
    /// A radio's sticks when they were last seen to move.
    rest: [f32; 4],
    /// Its throttle has been at the bottom since it last flew.
    ready: bool,
}

impl Legs {
    /// Does a radio take off now? Its throttle goes up from the bottom.
    pub fn takes_off(&mut self, pad: &Pad, mode: WalkMode) -> bool {
        let Some(radio) = pad.radio.filter(|_| mode != WalkMode::Fly) else {
            self.ready = false;
            return false;
        };
        self.ready |= radio.throttle <= THROTTLE.0;
        self.ready && radio.throttle >= THROTTLE.1
    }

    /// A radio has no springs on its throttle and flies whatever the settings say.
    fn radio(&mut self, r: &Radio, config: &CathedralConfig, mode: WalkMode, dt: f32) -> WalkInput {
        let now = r.all();
        let awake = now
            .iter()
            .zip(&self.rest)
            .any(|(a, b)| (a - b).abs() > 0.03);
        if awake {
            self.rest = now;
        }
        if mode == WalkMode::Fly {
            return WalkInput {
                drone: Some(Sticks {
                    throttle: r.throttle,
                    yaw: r.yaw,
                    pitch: r.pitch,
                    roll: r.roll,
                    boost: false,
                    awake,
                }),
                ..Default::default()
            };
        }
        let [right, forward] = stick([r.roll, r.pitch]);
        let [yaw, _] = stick([r.yaw, 0.0]);
        let turn = yaw * yaw.abs() * config.controller_sensitivity * TURN[0] * dt;
        WalkInput {
            forward,
            right,
            turn: [turn, 0.0],
            ..Default::default()
        }
    }

    /// This frame's movement; all zero when nobody touches the controller.
    pub fn step(
        &mut self,
        pad: &Pad,
        config: &CathedralConfig,
        mode: WalkMode,
        dt: f32,
    ) -> WalkInput {
        if let Some(r) = &pad.radio {
            return self.radio(r, config, mode, dt);
        }
        if mode == WalkMode::Fly && config.controller_fpv {
            self.sprint = false;
            return WalkInput {
                drone: pad.there.then(|| sticks(pad)),
                ..Default::default()
            };
        }
        self.walk(pad, config, dt)
    }

    fn walk(&mut self, pad: &Pad, config: &CathedralConfig, dt: f32) -> WalkInput {
        let [right, forward] = stick(pad.left);
        if pad.pressed.contains(&Button::LeftStick) {
            self.sprint = true;
        }
        if right == 0.0 && forward == 0.0 {
            self.sprint = false;
        }
        let look = stick(pad.right);
        // Squared: fine aim near the middle.
        let gain = look[0].hypot(look[1]) * config.controller_sensitivity * dt;
        let up = if config.controller_invert_y {
            1.0
        } else {
            -1.0
        };
        WalkInput {
            forward,
            right,
            // A tap shorter than a frame still jumps.
            up: f32::from(u8::from(pad.south || pad.pressed.contains(&Button::South)))
                - f32::from(u8::from(pad.east)),
            look: [0.0; 2],
            turn: [look[0] * gain * TURN[0], look[1] * gain * TURN[1] * up],
            run: self.sprint || pad.right_trigger,
            drone: None,
        }
    }
}

/// The keys' and the mouse's movement together with the controller's.
pub fn both(keys: WalkInput, pad: WalkInput) -> WalkInput {
    let sum = |a: f32, b: f32| (a + b).clamp(-1.0, 1.0);
    WalkInput {
        forward: sum(keys.forward, pad.forward),
        right: sum(keys.right, pad.right),
        up: sum(keys.up, pad.up),
        look: keys.look,
        turn: pad.turn,
        run: keys.run || pad.run,
        drone: pad.drone,
    }
}

/// The controllers plugged in. The one touched last counts.
#[cfg(windows)]
pub struct Pads {
    gilrs: Option<gilrs::Gilrs>,
    active: Option<gilrs::GamepadId>,
    /// The first channels of each, as they come.
    raw: Vec<Raw>,
}

#[cfg(windows)]
struct Raw {
    id: gilrs::GamepadId,
    channels: [Option<f32>; 4],
    /// Where they were when it last counted as touched.
    rest: [f32; 4],
}

#[cfg(windows)]
impl Pads {
    pub fn new() -> Pads {
        // Its own dead zones are off: `stick` has a round one.
        let gilrs = gilrs::GilrsBuilder::new()
            .with_default_filters(false)
            .build();
        Pads {
            gilrs: gilrs.map_err(|e| outln!("no controllers: {e}")).ok(),
            active: None,
            raw: Vec::new(),
        }
    }

    fn radio(p: &gilrs::Gamepad, config: &CathedralConfig) -> bool {
        match config.radio {
            RadioMode::Yes => true,
            RadioMode::No => false,
            RadioMode::Auto => {
                let ids = (p.vendor_id().unwrap_or(0), p.product_id().unwrap_or(0));
                // Windows knows it, or the list of controllers does, or it has a D-pad.
                let known = p.uuid() == [0; 16]
                    || p.mapping_source() == gilrs::MappingSource::SdlMappings
                    || p.axis_code(gilrs::Axis::DPadX).is_some();
                is_radio(ids, p.name(), known)
            }
        }
    }

    /// Note a channel before it is taken for some stick or button. True: a radio's stick has moved.
    fn note(&mut self, e: &gilrs::Event) -> bool {
        use gilrs::{Axis, EventType};
        // Windows' numbers: kind 1 is an axis, counted from 0.
        let (code, v) = match e.event {
            // These were turned over to have up positive.
            EventType::AxisChanged(Axis::LeftStickY | Axis::RightStickY, v, c) => (c, -v),
            EventType::AxisChanged(_, v, c) => (c, v),
            EventType::ButtonChanged(_, v, c) => (c, v * 2.0 - 1.0),
            _ => return false,
        };
        let code = code.into_u32();
        let i = (code & 0xffff) as usize;
        if code >> 16 != 1 || i >= 4 {
            return false;
        }
        let at = match self.raw.iter().position(|r| r.id == e.id) {
            Some(at) => at,
            None => {
                self.raw.push(Raw {
                    id: e.id,
                    channels: [None; 4],
                    rest: [0.0; 4],
                });
                self.raw.len() - 1
            }
        };
        let raw = &mut self.raw[at];
        raw.channels[i] = Some(v);
        let moved = (v - raw.rest[i]).abs() > 0.1;
        if moved {
            raw.rest[i] = v;
        }
        moved
    }

    /// Never waits.
    pub fn poll(&mut self, config: &CathedralConfig) -> Pad {
        use gilrs::ev::filter::axis_dpad_to_button;
        use gilrs::{Axis, Button as B, EventType, Filter};
        let mut pad = Pad::default();
        // Out of `self` meanwhile, for `note`.
        let Some(mut gilrs) = self.gilrs.take() else {
            return pad;
        };
        let g = &mut gilrs;
        while let Some(e) = g.next_event() {
            let moved = self.note(&e);
            if e.event != EventType::Connected
                && e.event != EventType::Disconnected
                && Self::radio(&g.gamepad(e.id), config)
            {
                // Its switches are no buttons, and it is never quite still.
                if moved {
                    self.active = Some(e.id);
                }
                continue;
            }
            let Some(e) = Some(e).filter_ev(&axis_dpad_to_button, g) else {
                break;
            };
            match e.event {
                EventType::Connected => {
                    let p = g.gamepad(e.id);
                    let what = if Self::radio(&p, config) {
                        format!("RC radio, channels {}", config.radio_channels)
                    } else {
                        "game controller".into()
                    };
                    outln!("controller: {} ({what})\n{HELP}", p.name());
                    self.raw.retain(|r| r.id != e.id);
                    self.active.get_or_insert(e.id);
                }
                EventType::Disconnected => {
                    outln!("controller unplugged");
                    if self.active == Some(e.id) {
                        self.active = None;
                    }
                }
                EventType::AxisChanged(_, v, _) if v.abs() > 0.5 => self.active = Some(e.id),
                EventType::ButtonPressed(b, _) => {
                    self.active = Some(e.id);
                    pad.pressed.extend(match b {
                        B::South => Some(Button::South),
                        B::East => Some(Button::East),
                        B::West => Some(Button::West),
                        B::North => Some(Button::North),
                        B::LeftTrigger => Some(Button::LeftShoulder),
                        B::RightTrigger => Some(Button::RightShoulder),
                        B::LeftTrigger2 => Some(Button::LeftTrigger),
                        B::Select => Some(Button::Select),
                        B::Start => Some(Button::Start),
                        B::LeftThumb => Some(Button::LeftStick),
                        B::RightThumb => Some(Button::RightStick),
                        B::DPadUp => Some(Button::Up),
                        B::DPadDown => Some(Button::Down),
                        B::DPadLeft => Some(Button::Left),
                        B::DPadRight => Some(Button::Right),
                        _ => None,
                    });
                }
                _ => {}
            }
        }
        if let Some(p) = self.active.and_then(|id| g.connected_gamepad(id)) {
            pad.there = true;
            if Self::radio(&p, config) {
                let raw = self.raw.iter().find(|r| r.id == p.id());
                let channels = raw.map_or([None; 4], |r| r.channels);
                pad.radio = Some(Radio::new(&channels, &config.radio_channels));
                pad.pressed.clear();
                self.gilrs = Some(gilrs);
                return pad;
            }
            pad.left = [p.value(Axis::LeftStickX), p.value(Axis::LeftStickY)];
            pad.right = [p.value(Axis::RightStickX), p.value(Axis::RightStickY)];
            pad.south = p.is_pressed(B::South);
            pad.east = p.is_pressed(B::East);
            pad.right_trigger = p.is_pressed(B::RightTrigger2);
        }
        self.gilrs = Some(gilrs);
        pad
    }
}

/// Windows only, as the app is.
#[cfg(not(windows))]
pub struct Pads;

#[cfg(not(windows))]
impl Pads {
    pub fn new() -> Pads {
        Pads
    }

    pub fn poll(&mut self, _: &CathedralConfig) -> Pad {
        Pad::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn walk(pad: &Pad) -> WalkInput {
        Legs::default().walk(pad, &CathedralConfig::default(), DT)
    }

    #[test]
    fn a_stick_let_go_does_nothing() {
        // Worn sticks don't come back to the exact middle.
        let idle = Pad {
            left: [0.08, -0.1],
            right: [-0.1, 0.07],
            ..Default::default()
        };
        assert_eq!(walk(&idle), WalkInput::default());
        let broken = Pad {
            left: [f32::NAN, 1.0],
            right: [f32::INFINITY, 0.0],
            ..Default::default()
        };
        assert_eq!(walk(&broken), WalkInput::default());
    }

    #[test]
    fn walking_goes_by_how_far_and_which_way() {
        let push = |x, y| {
            let w = walk(&Pad {
                left: [x, y],
                ..Default::default()
            });
            (w.right, w.forward)
        };
        assert_eq!(push(0.0, 1.0), (0.0, 1.0));
        assert_eq!(push(-1.0, 0.0), (-1.0, 0.0));
        let slow = push(0.0, 0.4).1;
        assert!(slow > 0.2 && slow < 0.4, "{slow}");
        // Square gates: not faster in the corners.
        let (r, f) = push(1.0, 1.0);
        assert!((r.hypot(f) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn looking() {
        let look = |x, y, invert| {
            let config = CathedralConfig {
                controller_invert_y: invert,
                ..Default::default()
            };
            let pad = Pad {
                right: [x, y],
                ..Default::default()
            };
            Legs::default().walk(&pad, &config, DT).turn
        };
        // Right is right; up is up unless inverted (down is positive).
        assert!((look(1.0, 0.0, false)[0] - TURN[0] * DT).abs() < 1e-6);
        assert!(look(0.0, 1.0, false)[1] < 0.0 && look(0.0, 1.0, true)[1] > 0.0);
        // Half way is well under half as fast.
        assert!(look(0.5, 0.0, false)[0] < 0.3 * look(1.0, 0.0, false)[0]);
    }

    #[test]
    fn a_click_runs_until_the_stick_is_let_go() {
        let mut legs = Legs::default();
        let config = CathedralConfig::default();
        let mut pad = Pad {
            left: [0.0, 1.0],
            pressed: vec![Button::LeftStick],
            ..Default::default()
        };
        assert!(legs.walk(&pad, &config, DT).run);
        pad.pressed.clear();
        assert!(legs.walk(&pad, &config, DT).run);
        pad.left = [0.0; 2];
        assert!(!legs.walk(&pad, &config, DT).run);
        pad.left = [0.0, 1.0];
        assert!(!legs.walk(&pad, &config, DT).run);
        pad.right_trigger = true;
        assert!(legs.walk(&pad, &config, DT).run);
    }

    #[test]
    fn flying_is_a_drones_sticks() {
        let pad = Pad {
            there: true,
            left: [0.05, 1.0],
            right: [-1.0, 0.0],
            ..Default::default()
        };
        let fly = |pad: &Pad, fpv| {
            let config = CathedralConfig {
                controller_fpv: fpv,
                ..Default::default()
            };
            Legs::default().step(pad, &config, WalkMode::Fly, DT)
        };
        let w = fly(&pad, true);
        let s = w.drone.unwrap();
        assert_eq!((s.throttle, s.yaw, s.pitch, s.roll), (1.0, 0.0, 0.0, -1.0));
        assert_eq!((w.forward, w.turn), (0.0, [0.0; 2]));
        // Unplugged, or the window left: nobody flies it.
        assert_eq!(fly(&Pad::default(), true).drone, None);
        // Off: as before there was a drone.
        assert_eq!(fly(&pad, false), walk(&pad));
    }

    #[test]
    fn a_controllers_throttle_is_off_in_the_middle() {
        let throttle = |y| {
            sticks(&Pad {
                left: [0.0, y],
                ..Default::default()
            })
        };
        assert_eq!(throttle(0.0).throttle, 0.0);
        assert_eq!(throttle(-1.0).throttle, 0.0);
        assert_eq!(throttle(1.0).throttle, 1.0);
        assert!(throttle(0.5).awake && !throttle(0.05).awake);
    }

    #[test]
    fn radios() {
        // Bottom, middle and top of the throttle; the order and direction of the channels.
        let at = |t| Radio::new(&[Some(0.5), Some(-1.0), Some(t), Some(0.25)], "AETR");
        assert_eq!(at(-1.0).all(), [0.5, -1.0, 0.25, 0.0]);
        assert_eq!((at(0.0).throttle, at(1.0).throttle), (0.5, 1.0));
        let r = Radio::new(&[Some(1.0), Some(0.5), Some(0.25), None], "TaER");
        assert_eq!(r.all(), [-0.5, 0.25, 0.0, 1.0]);
        // Not heard of yet: off.
        assert_eq!(Radio::new(&[None; 4], "AETR"), Radio::default());

        assert!(is_radio((0x1209, 0x4f54), "whatever", true));
        assert!(is_radio((1, 2), "Radiomaster TX16S Joystick", true));
        assert!(!is_radio((0x45e, 0x2ea), "Xbox One Controller", true));
        assert!(is_radio((1, 2), "Joystick", false));
    }

    #[test]
    fn a_radio_takes_off_with_its_throttle() {
        let config = CathedralConfig {
            controller_fpv: false,
            ..Default::default()
        };
        let mut legs = Legs::default();
        let pad = |throttle, pitch| Pad {
            there: true,
            radio: Some(Radio {
                throttle,
                pitch,
                ..Default::default()
            }),
            ..Default::default()
        };
        // Plugged in with the throttle up: not before it has been down.
        assert!(!legs.takes_off(&pad(0.6, 0.0), WalkMode::Walk));
        assert!(!legs.takes_off(&pad(0.0, 0.0), WalkMode::Walk));
        assert!(!legs.takes_off(&pad(0.05, 0.0), WalkMode::Walk));
        assert!(legs.takes_off(&pad(0.3, 0.0), WalkMode::Walk));
        // Landed by a key with the throttle still up: it stays down.
        assert!(!legs.takes_off(&pad(0.3, 0.0), WalkMode::Fly));
        assert!(!legs.takes_off(&pad(0.3, 0.0), WalkMode::Walk));

        // Exactly the sticks, no dead zone. A throttle left alone is not somebody moving it.
        let s = legs.step(&pad(0.3, 0.02), &config, WalkMode::Fly, DT).drone;
        let s = s.unwrap();
        assert_eq!((s.throttle, s.pitch, s.awake), (0.3, 0.02, true));
        let s = legs
            .step(&pad(0.31, 0.02), &config, WalkMode::Fly, DT)
            .drone;
        assert!(!s.unwrap().awake);
        // On foot the throttle does nothing.
        let w = legs.step(&pad(0.0, 1.0), &config, WalkMode::Walk, DT);
        assert_eq!((w.forward, w.up, w.drone), (1.0, 0.0, None));
    }

    #[test]
    fn a_quick_tap_jumps() {
        let tap = Pad {
            pressed: vec![Button::South],
            ..Default::default()
        };
        assert_eq!(walk(&tap).up, 1.0);
    }

    #[test]
    fn keys_and_controller_together() {
        let keys = WalkInput {
            forward: 1.0,
            look: [3.0, 4.0],
            ..Default::default()
        };
        assert_eq!(both(keys, WalkInput::default()), keys);
        let pad = walk(&Pad {
            left: [0.0, 1.0],
            ..Default::default()
        });
        assert_eq!(both(keys, pad).forward, 1.0);
    }

    #[test]
    fn the_strobe_can_be_switched_off() {
        assert_eq!(command(Button::Down), Some(Command::Strobe));
        assert_eq!(command(Button::RightShoulder), Some(Command::NextWorld(1)));
        assert_eq!(command(Button::South), None);
    }
}
