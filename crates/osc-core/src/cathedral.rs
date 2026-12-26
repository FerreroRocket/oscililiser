//! Phase 16 contract: the **Cathedral** (a walk-in Gothic church that plays the music).
//!
//! `osc-cathedral`'s Conductor (pure) turns `MusicState` + events into one [`CathedralState`] per frame;
//! `osc-cathedral-render` draws it. Everything that moves is a closed-form function of this state and the
//! static model (`osc_cathedral::model`), so a frame can be drawn from its state alone (deterministic).
//!
//! Units: metres, seconds, linear RGB. Right-handed: +X right, +Y up, the altar towards −Z.
//! Everything is finite. "0..1" levels may be exceeded only where a field says so.

use serde::{Deserialize, Serialize};

/// Linear RGB.
pub type Rgb = [f32; 3];
/// Alcoves with their own lamp (positions: `osc_cathedral::plan::alcoves`).
pub const NUM_ALCOVES: usize = 36;
/// Parts of the building that break away separately.
pub const NUM_ZONES: usize = 12;
/// Pulses of light travelling through the stone at once.
pub const NUM_PULSES: usize = 24;
/// Shadow-casting key lights.
pub const NUM_KEYS: usize = 2;

/// A part of the building. See [`CathedralState::zones`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum Zone {
    /// The nave's rib vault.
    NaveVault = 0,
    /// Left (−X) nave wall above the piers: arcade arches, triforium, clerestory.
    NaveWallL,
    /// Right (+X) nave wall.
    NaveWallR,
    /// Left aisle: its vault, outer wall and chapels.
    AisleL,
    /// Right aisle.
    AisleR,
    /// The nave piers.
    Piers,
    /// Crossing and transept arms.
    Crossing,
    /// Choir and apse.
    Apse,
    /// The altar's canopy and spire.
    Altar,
    /// West wall with the rose window (behind you as you enter).
    West,
    /// Floor slabs. Never falls away under the walker: only `float` and `out` ≤ 0.15 are used.
    Floor,
    /// Statues, chandeliers and other loose furniture.
    Furniture,
}

impl Zone {
    /// Every zone, in index order.
    pub const ALL: [Zone; NUM_ZONES] = [
        Zone::NaveVault,
        Zone::NaveWallL,
        Zone::NaveWallR,
        Zone::AisleL,
        Zone::AisleR,
        Zone::Piers,
        Zone::Crossing,
        Zone::Apse,
        Zone::Altar,
        Zone::West,
        Zone::Floor,
        Zone::Furniture,
    ];
}

/// Where we look from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CathedralCamera {
    /// Eye.
    pub pos: [f32; 3],
    /// Radians. 0 looks at the altar (−Z); positive turns left.
    pub yaw: f32,
    /// Radians. Positive looks up.
    pub pitch: f32,
    /// Radians. Positive leans left. Small (shake), but anything in a drone.
    pub roll: f32,
    /// Vertical field of view. Degrees.
    pub fov_deg: f32,
}

impl Default for CathedralCamera {
    fn default() -> Self {
        CathedralCamera {
            pos: [0.0, 1.7, -4.0],
            yaw: 0.0,
            pitch: 0.12,
            roll: 0.0,
            fov_deg: 72.0,
        }
    }
}

/// A shadow-casting spotlight raking the stone. As it moves, the carving's shadows change completely.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct KeyLight {
    /// Position.
    pub pos: [f32; 3],
    /// Point it aims at.
    pub target: [f32; 3],
    /// Colour × intensity. 1.0 = lights pale stone 10 m away to about mid grey.
    pub color: Rgb,
    /// Half-angle of the cone. Radians, 0.2..1.2.
    pub cone: f32,
}

/// One alcove's lamp.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AlcoveLight {
    /// Colour (peak channel about 1).
    pub color: Rgb,
    /// 0 dark .. 1 full; up to 1.5 on a hit.
    pub level: f32,
}

/// A front of light running through the stone's veins (shafts, ribs, tracery).
///
/// A vein point at flow distance `f` (metres along the structure from the floor, up a shaft and along the
/// rib to the keystone) shines by `level` × a comet shape: sharp ahead of `head`, fading over `width` behind.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pulse {
    /// Where the front is. Metres of flow; `down` pulses run towards 0. Outside about −5..60 = invisible.
    pub head: f32,
    /// Length of the tail. Metres.
    pub width: f32,
    /// Brightness. 0 = slot unused.
    pub level: f32,
    /// Colour.
    pub color: Rgb,
    /// The front runs towards the floor (tail above it).
    pub down: bool,
    /// Extra delay by distance: metres of flow the front lags per metre of |z − origin_z|, so a pulse can
    /// also run along the nave.
    pub lag: f32,
    /// See `lag`.
    pub origin_z: f32,
    /// Bit `z` set = zone `z` carries it.
    pub zones: u32,
}

/// What is projected on the stone, as if by projection mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
#[repr(u32)]
pub enum Skin {
    /// Bare stone.
    #[default]
    None = 0,
    /// Rippling water light and blue frost.
    Caustics,
    /// Leaded stained-glass cells, every cell its own colour.
    Glass,
    /// Carving and edges drawn in molten gold.
    Gold,
    /// Rings of light spreading from the altar with the music.
    Rings,
    /// Circuit-board traces with travelling packets.
    Circuit,
    /// The XY-scope voice waves drawn over walls and vault.
    Scope,
}

/// The projection on the stone: two skins cross-fading.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SkinMix {
    /// Current skin.
    pub a: Skin,
    /// The one it changes to.
    pub b: Skin,
    /// 0 = `a`, 1 = `b`.
    pub mix: f32,
    /// Brightness of the projection. 0..1.5.
    pub level: f32,
    /// Animation phase, runs with the music. Any value, continuous (wraps at 65536).
    pub phase: f32,
    /// Punch on hits (the pattern swells or brightens). 0..1.
    pub hit: f32,
}

/// How one zone is broken up. All 0 = whole. Effects add up; the renderer applies them per stone.
///
/// For a stone with rest position `p`, seed `s`, and `d` = distance from [`Break::epicentre`]: its own
/// progress lags as the shock arrives (`shock` radius).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ZoneBreak {
    /// Thrown outwards from the epicentre. 0 home .. 1 far out (20–60 m by seed, clearing the view).
    pub out: f32,
    /// Fallen into the depths: 0 home .. 1 gone below (accelerating, tumbling).
    pub fall: f32,
    /// Loosened and hovering: panels crumble open and their stones bob and turn. 0..1.
    pub float: f32,
    /// Joined the formation ([`Break::formation`]). 0..1.
    pub gather: f32,
    /// How much of the stone skeleton (ribs, shafts, arches, piers) has let go too, from the top down.
    /// The other amounts move the panels between it; what still stands stays put. 0..1.
    pub bones: f32,
}

/// The floor's own part in the show, for when everything else has gone.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FloorShow {
    /// 0 = the floor lies above the ground outside, 1 = the ground has come up over it (Aurora's meadow).
    pub sink: f32,
    /// Neon grid and inlay, over the marble. 0..1.
    pub neon: f32,
    /// The slabs move like an equaliser, away from the visitor. 0..1.
    pub dance: f32,
    /// What they move to: beats, continuous (wraps at 64).
    pub beat: f32,
}

/// Shapes the loose stones can form around the nave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
#[repr(u32)]
pub enum Formation {
    /// Slow tilted rings round the walker's space (Saturn).
    #[default]
    Rings = 0,
    /// A double helix along the nave.
    Helix,
    /// A tunnel of stones flying towards the altar.
    Tunnel,
    /// A hollow sphere.
    Sphere,
}

/// How the building is broken up.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Break {
    /// By [`Zone`].
    pub zones: [ZoneBreak; NUM_ZONES],
    /// Where the explosion started.
    pub epicentre: [f32; 3],
    /// Radius the shock has reached: stones further out are still at home. Metres (large = everywhere).
    pub shock: f32,
    /// Slow time for hovering and turning; speeds up with the music. Continuous seconds.
    pub drift: f32,
    /// Beat jolt: loose stones jump outwards. 0..1, decaying.
    pub jolt: f32,
    /// Glowing cracks in the still-standing stone. 0..1.
    pub crack: f32,
    /// See [`Formation`].
    pub formation: Formation,
    /// Turns of the formation. Continuous.
    pub turn: f32,
    /// The stones have weight: they part along their joints, start slowly and shed bricks and dust. Off = the
    /// classic look's motion.
    pub heavy: bool,
    /// With `heavy`: how violently stones part now, 0 = they crumble off, 1 = an explosion.
    pub blast: f32,
}

/// What lies outside the church.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u32)]
pub enum World {
    /// Stars and moonlight. The quiet default.
    #[default]
    Night = 0,
    /// A vast nebula with galaxies and dancing XY-scope orbs.
    Nebula,
    /// A giant cyber koi circling under a crimson moon, trailing light and lightning.
    Koi,
    /// Golden sunset under teal aurora; grass that dances.
    Aurora,
    /// A crooked smugglers' town inside a giant skull, with a ring portal in its nose.
    Undercity,
    /// Dawn clouds and stars crossed by beams and streaking ships.
    Armada,
}

impl World {
    /// Every world, in index order.
    pub const ALL: [World; 6] = [
        World::Night,
        World::Nebula,
        World::Koi,
        World::Aurora,
        World::Undercity,
        World::Armada,
    ];
}

/// The world outside.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WorldState {
    /// Which one. It changes only while hidden or through `mix`.
    pub kind: World,
    /// The world it changes to.
    pub next: World,
    /// 0 = `kind`, 1 = `next`.
    pub mix: f32,
    /// Brightness of the world. 0..1.
    pub level: f32,
    /// How far it is revealed (walls gone). 0 = only through the windows. Drives its big objects. 0..1.
    pub reveal: f32,
    /// Continuous animation time; speeds up with energy. Seconds.
    pub phase: f32,
    /// Slow energy. 0..1.
    pub energy: f32,
    /// Bass now. 0..1.
    pub bass: f32,
    /// Treble now. 0..1.
    pub treble: f32,
    /// Kick punch, decaying. 0..1.
    pub kick: f32,
    /// Snare punch, decaying: lightning, beams. 0..1.
    pub snare: f32,
    /// Counts snares/strikes, to seed each one's shape.
    pub strike: u32,
}

/// Shapes the land outside can take ([`LandShow`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
#[repr(u32)]
pub enum LandShape {
    /// As the world is by itself.
    #[default]
    Calm = 0,
    /// Long rolling waves.
    Swell,
    /// Mountains as an equaliser: a band per bearing.
    Peaks,
    /// Walls rise on both sides and rush past.
    Canyon,
    /// Terraces round the church, taking turns.
    Rings,
    /// The land winds into a spiral bowl.
    Vortex,
}

/// Bands of [`LandShow::bands`].
pub const LAND_BANDS: usize = 8;
/// Shocks running through the land at once.
pub const LAND_SHOCKS: usize = 4;

/// A ring running outwards through the land.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LandShock {
    /// Metres from the middle of the church.
    pub radius: f32,
    /// 0 = slot unused .. 1.
    pub level: f32,
    /// Half its width. Metres.
    pub width: f32,
    /// Its colour: turns from the land's `hue`. -0.5..0.5.
    pub hue: f32,
}

/// Reactive environments (Phase 17): the landscape's own show. All 0 = the land lies as it always did.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LandShow {
    /// 0 off .. 1 on. Scales everything.
    pub amount: f32,
    /// Shape now.
    pub a: LandShape,
    /// The shape it changes to.
    pub b: LandShape,
    /// 0 = `a`, 1 = `b`.
    pub mix: f32,
    /// How high the shapes stand. 0..1.5.
    pub height: f32,
    /// The user's own share of the hills' and waves' height. 1 = as designed, 0..2.
    pub waves: f32,
    /// The user's own share of how far the city's buildings move. 1 = as designed, 0..2.
    pub wobble: f32,
    /// Phase of what moves. Seconds, continuous, faster with the energy (wraps only while off).
    pub travel: f32,
    /// Turns of the colour cycle. Continuous (wraps at 64).
    pub hue: f32,
    /// Light in crests and veins. 0..1.
    pub glow: f32,
    /// The music from low to high. 0..1.
    pub bands: [f32; LAND_BANDS],
    /// See [`LandShock`].
    pub shocks: [LandShock; LAND_SHOCKS],
}

/// Everything the renderer needs for one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CathedralState {
    /// Show time. Seconds.
    pub time: f32,
    /// Position in the beat, 0..1.
    pub beat_phase: f32,
    /// Position in the bar, 0..1.
    pub bar_phase: f32,
    /// The eye (set by the app from the walker, after the Conductor added its shake).
    pub camera: CathedralCamera,
    /// Theme colours: 0 main, 1 accent, 2 deep, 3 spark.
    pub colors: [Rgb; 4],
    /// Soft fill light (colour × intensity). Keeps the architecture readable.
    pub ambient: Rgb,
    /// The shadow-casting lights.
    pub keys: [KeyLight; NUM_KEYS],
    /// The alcoves' lamps.
    pub alcoves: [AlcoveLight; NUM_ALCOVES],
    /// Light of the stained-glass windows. 0..1.5.
    pub windows: f32,
    /// Steady glow of the veins (bass). 0..1.
    pub veins: f32,
    /// Fronts of light in the veins.
    pub pulses: [Pulse; NUM_PULSES],
    /// The projection on the stone.
    pub skin: SkinMix,
    /// 0 = stone; 1 = the stone is gone and only its neon skeleton stands (Tron). In between it dissolves.
    pub skeleton: f32,
    /// Brightness of the skeleton's lines, also over solid stone. 0..1.5.
    pub lines: f32,
    /// Every line of the standing stone is a neon tube that lights the church around it. 0..1.
    pub overlay: f32,
    /// How the building is broken up.
    pub broken: Break,
    /// What the floor does.
    pub floor: FloorShow,
    /// The world outside.
    pub world: WorldState,
    /// What the land out there does by itself.
    pub land: LandShow,
    /// Light shafts and haze. 0..1.
    pub haze: f32,
    /// Overall exposure (dynamics). About 0.3..1.3.
    pub exposure: f32,
    /// Full-screen flash. **Written only from the `FlashLimiter`** (CLAUDE.md rule 6).
    pub strobe: f32,
    /// Its colour.
    pub strobe_color: Rgb,
    /// Photosensitivity guard for everything else: the renderer dims the frame so the relative luminance of
    /// a quarter of the screen never rises faster than this. Per second; infinite-ish (≥ 100) = off, only
    /// when the user switched both flash limits off.
    pub max_rise: f32,
}

impl Default for CathedralState {
    fn default() -> Self {
        CathedralState {
            time: 0.0,
            beat_phase: 0.0,
            bar_phase: 0.0,
            camera: CathedralCamera::default(),
            colors: [
                [0.05, 0.75, 1.0],
                [0.1, 1.0, 0.8],
                [0.02, 0.08, 0.6],
                [0.8, 1.0, 1.0],
            ],
            ambient: [0.012, 0.016, 0.03],
            keys: [
                KeyLight {
                    pos: [-5.0, 17.0, -8.0],
                    target: [3.0, 9.0, -40.0],
                    color: [1.0, 0.85, 0.65],
                    cone: 0.8,
                },
                KeyLight::default(),
            ],
            alcoves: [AlcoveLight {
                color: [0.05, 0.3, 1.0],
                level: 0.6,
            }; NUM_ALCOVES],
            windows: 0.5,
            veins: 0.2,
            pulses: [Pulse::default(); NUM_PULSES],
            skin: SkinMix::default(),
            skeleton: 0.0,
            lines: 0.0,
            overlay: 0.0,
            broken: Break::default(),
            floor: FloorShow::default(),
            world: WorldState {
                level: 0.6,
                ..WorldState::default()
            },
            land: LandShow::default(),
            haze: 0.4,
            exposure: 1.0,
            strobe: 0.0,
            strobe_color: [1.0; 3],
            max_rise: 0.3,
        }
    }
}
