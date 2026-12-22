# Phase 17: reactive environments

**Wish (user):** a toggle in the control panel. With it on, the whole landscape outside the Cathedral shifts in shape, changes
colour and dances, as the church does, but as a thing of its own. It matters most when the church has broken away and only
fragments and pillars are left.

## Rules
- Off = the picture of 0.6.1, pixel for pixel. No quality is traded for speed anywhere.
- The land has its own mind: its own shapes, timing and colour cycle, on the same beat. When the church explodes the land
  answers a moment later; when the church is whole, it moves only gently behind the windows.
- Everything is a closed-form function of the state (rule 2). Nothing reaches into the church: the ground stays below the
  floor inside the footprint and keeps clear of the walker, except Aurora's meadow, which already may.
- Brightness goes through the renderer's `max_rise` guard; colour changes glide. No strobing (rule 6).
- Off costs nothing. On: at most about 1.5 ms at 3440x1440 on the user's RTX 4060 Ti (to be measured by them).

## Contract: `CathedralState::land: LandShow` (osc-core)
| Field | Meaning |
|---|---|
| `amount` | 0 off .. 1 on; glides over 1.5 s when toggled, and scales everything |
| `a`, `b`, `mix` | shape now, shape next, cross-fade (`LandShape`) |
| `height` | how high the shapes stand, 0..1.5: energy, builds raise it, drops slam it |
| `travel` | continuous phase of what moves; faster with energy |
| `hue` | turns of the colour cycle, continuous |
| `glow` | light in the land's veins and crests, 0..1 |
| `bands` | 8 bands, low to high, 0..1, smoothed (fast up, slow down) |
| `shocks` | 4 rings running outwards: radius m, strength, width m, hue offset |

Shapes: **Calm** (as the world is), **Swell** (long rolling waves), **Peaks** (mountains as an equaliser: one band per bearing),
**Canyon** (walls rise either side and rush past), **Rings** (terraces round the church, stepping to the beat), **Vortex** (the
land winds into a spiral bowl). A new shape every 8 or 16 bars and on drops; breakdowns go to Calm or Swell; silence to Calm.

## What each world does
- **Night, Nebula, Koi, Armada** have no ground today. They get one shared morphing terrain, in the world's own material:
  moonlit glass dunes, dust and crystal, a black lake with neon crests, a deck of cloud peaks.
- **Aurora:** the plain and hills themselves take the shapes, with the grass riding on them; light runs through the grass.
- **Undercity:** houses pump and shift by band, rows light up in turn, the portal and ribs answer the shocks.
  The houses' windows light up with the music (the user's third wish): floor by floor like level meters, waves of them with the shocks.
- **Skies react as fully as the land** (the user's second wish): they change shape, change colour and dance, not just a tint.
  Nebula: clouds billow, wind into the land's shape and split open, the towers of dust grow by band, galaxies spin up. Night: the
  Milky Way bends and flows, the cloud sea heaves. Koi: the moon's halo and clouds ripple. Aurora: curtains stand as an equaliser
  and fold with the shape. Undercity: light and fog pour through the holes. Armada: cloud decks part and roll. Shocks cross every
  sky as soft fronts of light, a little after they cross the land.
- **Big things** (orbs, koi, ships): follow the shape in formation where that is cheap.

## Work split
| Task | Who | Files |
|---|---|---|
| Contract, uniform, shared WGSL (`world_react.wgsl`) | lead | osc-core, frame.rs, frame.wgsl |
| A: the land's mind | light model | osc-cathedral `conductor/land.rs` + tests |
| B: toggle, key, lab flag, schema | light model | config, panel, app, lab |
| C: shared terrain, 4 worlds | strong model | `world_land.wgsl`, world.rs, their shaders |
| D: Aurora and Undercity | strong model | their two shaders |
| Join, look at clips, tune, performance, flash tests | lead | all |

## Done when
- `cathedral.reactive_world` toggles live from the panel and with a key, both looks, all six worlds.
- Toggle off: pixel-identical to 0.6.1 in stills of every world. On: clips watched for every world and every shape.
- The land never pokes through the standing church; flash guard tests cover the toggle, on, off and switching.
- fmt, clippy, all tests, Windows build.

## Status
Built, on the branch, not released. Mind: `conductor/land.rs` (tunables `LAND_*` in tune.rs). Shared shapes and colours:
`world_react.wgsl`. Land of the four worlds without ground: `world_land.wgsl`. Items that only exist while on: `reactive(..)` in
world.rs. Panel: REACTIVE WORLDS; key `R`; `osc-lab cathedral --reactive`; `church_preview --land <shape> ..`.
- Off: identical to 0.6.1 in stills of five worlds; the Undercity differs by 1/255 in a few pixels (shader compiler rounding).
- Flash guard: covers the land at its loudest, and toggling at 10 Hz in every world.
- Cost on the software renderer, `scene` pass at 960x400, on against off: about 1.7-2.2x in Night, Nebula, Koi and Armada,
  1.3-1.8x in Aurora, 1.1-1.2x in the Undercity. Not measured on a real GPU.
- Weak spots: Calm land is rather flat; steep cloud faces in Armada look like rock; distant hills in Aurora may pop slightly when toggled.

### Clouds with depth (after the first preview)
The user: the skies "look like a skybox image being stretched". They were: the painted skies were looked up at bent directions.
- The bending is gone (`sky_warp`, `sky_form`); painted skies stay put, as what is infinitely far off, and only change colour.
- `world_air.wgsl`: a volume in metres round the church, marched from the eye in `World::prepare` (pass `air`, size of the sky), laid
  over the painted sky and, coarser, into the all-round map. `body()` = each land shape as a solid of cloud; `air_of()` = each world's
  matter and light; two lamps, billows shade themselves; bands, shocks (shells) and lightning light it from inside.
- `islets`: up to 70 rocks that ride in the shapes; each vertex marches the cloud between it and the eye, so they sink into it.
- Clouds lie behind all land and church (they are composed with the sky): none pass in front of a mountain.
- Cost on the software renderer at 960x400: `air` about 30 ms, `scene` +9 to +14 %. Not measured on a real GPU.

### The user's sliders
`cathedral.land_waves` and `cathedral.building_wobble` (0..2, 1 = as designed; Cathedral tab, under REACTIVE WORLDS). They reach the
shaders as `LandShow::waves` / `wobble` (`F.land3`, `hill_share()` / `wobble()`), eased in `land.rs`. The first scales the hills and
what has to stay clear of them (koi, ships, orbs), the second the Undercity's houses, towns, rocks and struts. Clouds keep their size.
