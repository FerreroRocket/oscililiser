# Phase 16: the Cathedral

A walk-in 3D Gothic church that plays the music, as its own app started from the control panel (`osc-app --cathedral`).
Think "Light of Creation" (Votivkirche, Vienna) made for Orbital and the Prodigy.

## The request, in short
- Walk around inside a giant church. Every alcove has its own lamp, any colour. Light flows and pulses in the veins of the stone.
- The key light moves, so the carving throws completely new shadows.
- On drops the walls fall or explode out and show vast worlds: space with many orbs, a giant glowing fish, golden plains under
  aurora, a cyber undercity, a sky full of ships. The building splits into floating stones that gather and burst with the music.
- At times it is only a Tron neon skeleton; at times it just stands there, majestic, with the alcoves flashing.
- Smooth on an RTX 4060 Ti.

## Decisions
- **Rust + wgpu, not Unreal.** The analysis runs in-process (no IPC latency), the app stays one small installer, the model is
  procedural (no assets), and frames can be rendered and checked headless.
- **Closed-form.** Each frame is a function of `CathedralState` and the static model: stones fly in the vertex shader.
- **Forward shading, 4× MSAA, depth prepass.** Intricate stone and thin neon lines need real antialiasing. Each stone knows
  the ≤ 8 alcove lamps that reach it, so 36 lamps cost almost nothing. Two shadow-mapped key lights.
- **Flashes.** `strobe` comes only from a `FlashLimiter`. Everything else that brightens (worlds, alcoves, explosions) goes
  through the renderer's *guard*: the brightness of a quarter of the screen can't rise faster than `max_rise` per second.

## Contracts
`osc-core/src/cathedral.rs` (state), `osc-cathedral/src/{plan,model}.rs` (plan and model), `osc-cathedral-render/src/frame.rs`
with `shaders/frame.wgsl` (uniform), `[cathedral]` in `config/default.toml`.

## Budget (RTX 4060 Ti, 1440p, 60 fps or better)
≤ 2.5 M triangles full, ≤ 0.7 M simplified, ≤ 6000 stones; ≤ 12 ms a frame at High. Always the full resolution, unless it may scale to hold
`cathedral.target_fps` (0 = off, the default).

## How the show works
- `osc-cathedral/src/conductor/`: `arc` holds the score of a 32-bar drop (explosion, gathered shapes, neon skeleton, three
  worlds, home); `breakup` flies the stones; `drift` opens the building gently in songs that never drop; `lamps`, `looks`
  and `tune` do the lamps, key light, skins, worlds and colours; `veins` sends light along the stone; `ear` smooths the music.
- Only a real `DropStart` may open the church in the first 45 s of a song.
- `walk.rs` is the visitor (walk, fly, collisions), `walk/tour.rs` the camera that takes over after `cathedral.tour_after_s`.
- Worlds: nebula with orbs, cyber koi, aurora plain, undercity, armada, night landscape (`shaders/world_*.wgsl`).

## Checked
- All unit and integration tests, clippy with `-D warnings`, a Windows cross-check of `osc-app`.
- Eight annotated songs and the synthesised demo song through the conductor: each one with drops shows 18–45 s of skeleton and
  four or more worlds; Halcyon (no drops) opens gently, without strobes.
- Frames and clips rendered in software and looked at.
- A code review for faults that only show on real GPUs. Fixed: powers of slightly negative numbers (NaN on some GPUs, spread by
  the bloom), jumps when animation clocks started over, the resolution governor chasing a frame rate the display can't
  show, the window freezing while loading, both apps running at once.

## After the user's first try
They liked it ("very good") and asked for these:
- **No drifting lamp in quiet parts.** Key lights stand outside as moonlight through the windows (`lamps::CALM`), fade from
  one to the next, and never travel. The haze shows no ball of light round a lamp.
- **Natural breaking.** `crumble.rs` gives every part a role. *Panels* (vault webs, wall fields, glass) open from their middle
  with ragged edges; *bones* (ribs, shafts, arches, piers) stand as a stone skeleton until `ZoneBreak::bones` takes them too,
  top first. The shader computes the same field per pixel (`crumble_at` in `geometry.wgsl`: **keep the two alike**).
- **Neon over the stone** (`CathedralState::overlay`): every edge a tube that lights the stone beside it, on the whole church,
  in some phrases and at the height of a build-up.
- **Undercity:** a crooked smugglers' town inside a giant skull (its nose holds the portal), instead of a grid of towers. Two
  continuous street walls (`plot`, `street_box`: 32 plots, 27 storeys a side) lean in over the church, tapered towers hang from
  eight giant ribs (`hang_box`), teal mist (`mist`) sets the layers apart, and slow shafts of light (`vs_rays`) fall through.
  The model is the user's fifth reference picture.
- **A living floor** (`FloorShow`): over the aurora plain it sinks into the meadow and comes back (really the meadow rises over
  it, so the visitor's height never changes); elsewhere it turns to neon or its slabs dance. Slabs only ever sink, and never
  near the visitor or under a pier.
- **Grass at arm's length:** fine curved blades (`vs_lawn`) within 6.4 m of the eye blend into the bigger ones beyond.
- **No invisible walls.** A `Collider` knows its zone and role and counts only while its stone stands. Stone that comes back
  round the visitor eases them out. A visitor outside through a hole is brought back in the same way.

## The new look
`cathedral.look` = `new` (default) | `classic`. Classic is release 0.5.0's picture, verified pixel-identical in 8 scenes. Panel:
Cathedral tab > LOOK; key `G` switches live for the session; the F3 overlay shows the look; `osc-lab cathedral --look`,
`church_preview --look`.
- **Bounced light:** the church is voxelised at 0.5 m (`voxel.rs`); after the shadow maps, compute passes light it and a
  43×34×81 grid of probes (`bounce.rs`, `gi.wgsl`). Quality sets the rays per probe (4/8/12).
- **Surfaces** (`look_new.wgsl`): soft-edged shadows, GGX, scanned CC0 Poly Haven materials (`skins.rs`,
  `assets/materials/README.md`), half-resolution contact shadows (`contact.wgsl`) from a depth prepass in its own pass.
- **Air and image:** haze lit by the probes (`haze_new.wgsl`); `settle.wgsl` joins the MSAA samples and steadies standing
  stone over time (no jitter); film tone curve in `post.wgsl`.
- **Structure:** the shaders call `look_*` hooks, implemented by `look_classic.wgsl` / `look_new.wgsl`. The new look is built
  lazily on first use. The flash guard is tested for both looks and for switching.

## Not checked yet
- **The new look on a real GPU:** 0.6.1 on the user's PC (3440×1440 screen, RTX 4060 Ti): about 70 to 80 fps inside the whole
  church, dips to 65, and 110 to 130 once it has broken away (0.6.0: 65 to 110; classic 140 to 180). The target was above 90.
- **Per-pass GPU times on a real GPU.** Only the fps is known. If it is slow: `cathedral.quality`,
  then `cathedral.target_fps` (off by default: the user found the changing resolution soft and pixelated). Press `I` for a debug line; resolution changes are printed.
- **Real recordings.** The songs were played from their annotations; only the demo song went through the analysis as audio.

### The new look's break-up
`Break::heavy` (set by `Conductor::set_look`) gives stones weight: drops still explode (`Ease::Blast`: hard start, long
glide; `Break::blast` = 1), later changes come down slowly instead. `crumble_at` then breaks along 0.62 m courses, brick
by brick, and flying stones go on losing bricks. `debris.rs` sheds chunks (debris.wgsl, scene pass) and dust (dust.wgsl,
additive in the half-size haze pass, lit by the keys and probes) from each stone that lets go; both fly closed-form
paths from a birth time, in fixed-size rings (`Tier::bits`). Classic: `heavy` = false, frame-identical to 0.5.0 through a
whole blast.

### Speed-up after 0.6.0 (the picture must not change: the user's rule)
Verified pixel-identical to 0.6.0 in 10 still scenes per look, and frame-identical through two drops (new) and one (classic).
On the software renderer broken scenes take 9-14 % less time, the whole church about the same. Released as 0.6.1.
- Only crumbled stones get the depth test for holes (`DrawList::depth`); the colour pass keeps the old draw order, because
  where stones touch the last one drawn shows. Drawing the mirror near to far was tried and dropped for that reason.
- Probe rays look up a bit per voxel (`Voxels::filled`) before they fetch its light.
- No shadow taps on faces turned away from a key light, no probe light in haze outside the grid, no noise for hidden dust.

## Known weak spots
- The choir walls are plain, and the statues are simple.
- Low quality has no reflections in the floor.
- The church is at its budget (5,982 stones, 2.5 M triangles): new detail has to replace something.

## Bursting on the beat (after v0.8.5)
The user found the explosions sluggish. `osc-lab cathedral-hits` follows the stones ahead of the walker after every drop, as
the app would show it live. Before: drops were found at the right time and reported about 70 ms after the hit, but the stones were
seen to move only 300-500 ms after it, and in Selecta two drops of four hardly broke the church at all.
- **The blast is quick:** the shock front runs at 500 m/s (75 before), and the hard start of `Ease::Blast` takes under
  0.4 s (1.2 before), then the same long glide. Shapes let go in half a second.
- **It catches up:** a drop reported late bursts as if it had started on the hit (`Ear::drop_hit`, up to 120 ms).
- **A drop always explodes.** It could pick a slow crumble or the neon skeleton before; those are left to the score and the
  bars in between.
- **The score's bursts are on phrase starts** (`arc.rs`: bars 16, 24 and 32; before 15, 21 and 28). The one at bar 15 broke the church a
  bar before the music's own next drop, which then had nothing left to break. A drop 8 bars or more into the score starts it again.
- **Now:** on Selecta (real audio) and six scripted songs, 20 of 22 drops have nearly every loose panel moving 150 ms after the hit.
  The two others, both in Liquor & Cigarettes, land while the stones are already out.
