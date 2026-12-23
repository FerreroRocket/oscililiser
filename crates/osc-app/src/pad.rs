//! Game controllers in the Cathedral.
//!
//! The sticks walk and look, by how far they are pushed; the buttons do what keys do ([`command`]). Everything
//! but [`Pads`], which asks Windows, is plain arithmetic.

use crate::cathedral::Command;
use osc_cathedral::{Sticks, WalkInput, WalkMode};
use osc_core::config::CathedralConfig;

/// What the buttons do (printed with the keys).
pub const HELP: &str = "\
  controller: left stick walk (click: run) · right stick look · A jump · right trigger run
  Y walk / fly, as an FPV drone: left stick throttle and turn · right stick lean · right trigger boost
    or, with that off (control panel): sticks as in walking · A up · B down
  X neon skeleton · left trigger building whole / broken / auto · LB RB world · Menu tour · View frames per second
  D-pad down strobe on / off · up 3D · left right 3D strength · right stick click reactive worlds
  (PlayStation: A is cross, B circle, X square, Y triangle)";

/// A stick this near its middle is let go; this far out it is all the way.
const DEAD: f32 = 0.15;
const FULL: f32 = 0.95;
/// The same for one direction of a drone's stick, which must not wake the other.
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
    /// Right and up are positive, −1..1.
    pub left: [f32; 2],
    pub right: [f32; 2],
    pub south: bool,
    pub east: bool,
    pub right_trigger: bool,
    pub pressed: Vec<Button>,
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
    Sticks {
        throttle: lever(pad.left[1]),
        yaw: lever(pad.left[0]),
        pitch: lever(pad.right[1]),
        roll: lever(pad.right[0]),
        boost: pad.right_trigger,
    }
}

/// Turns what the controller does into walking.
#[derive(Debug, Default)]
pub struct Legs {
    /// Running since a click of the left stick, until it is let go.
    sprint: bool,
}

impl Legs {
    /// This frame's movement; all zero when nobody touches the controller.
    pub fn step(
        &mut self,
        pad: &Pad,
        config: &CathedralConfig,
        mode: WalkMode,
        dt: f32,
    ) -> WalkInput {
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
        }
    }

    /// Never waits.
    pub fn poll(&mut self) -> Pad {
        use gilrs::ev::filter::axis_dpad_to_button;
        use gilrs::{Axis, Button as B, EventType, Filter};
        let mut pad = Pad::default();
        let Some(g) = &mut self.gilrs else {
            return pad;
        };
        while let Some(e) = g.next_event().filter_ev(&axis_dpad_to_button, g) {
            match e.event {
                EventType::Connected => {
                    outln!("controller: {}\n{HELP}", g.gamepad(e.id).name());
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
            pad.left = [p.value(Axis::LeftStickX), p.value(Axis::LeftStickY)];
            pad.right = [p.value(Axis::RightStickX), p.value(Axis::RightStickY)];
            pad.south = p.is_pressed(B::South);
            pad.east = p.is_pressed(B::East);
            pad.right_trigger = p.is_pressed(B::RightTrigger2);
        }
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

    pub fn poll(&mut self) -> Pad {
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
