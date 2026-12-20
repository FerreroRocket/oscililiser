# Phase 13: custom colour presets

Make your own colour presets: set the colour of each element, give the oscilloscope a gradient, change
colours over time (e.g. a rainbow step on every drop), and colour particular sounds (e.g. strong kicks
light blue). The contract lives in `crates/osc-core/src/color.rs`; this page is the user-facing format.

## Where presets live

In your settings file (or any file passed to `osc-lab render --preset`):

```toml
[color]
preset = "ice"              # the active preset; "" = the built-in director.palette

[color.presets.ice]         # a preset; names are 1–32 characters of A–Z a–z 0–9 _ -
base = "prodigy"            # built-in palette for every colour not set here
# ...
```

Colours are written either as `"#rrggbb"` / `"#rgb"` (sRGB, as in a colour picker) or as `[r, g, b]` linear RGB
(values above 1 are HDR: brighter than white, they bloom).

With no preset active everything is drawn exactly as before Phase 13 (checked: the same timestamps rendered
before and after are byte-identical PNGs).

## Elements

```toml
[color.presets.ice]
elements.scope = "#3060ff"        # the oscilloscope trace (when it has no gradient)
elements.lissajous = "#40ffa0"
elements.zigzag = "#ffffff"
elements.lasers = "#ff40c0"
elements.split_laser = "#ff40c0"
elements.spotlight = "#ffd040"
elements.spot_beam = "#ffd040"
elements.sweeps = "#40c0ff"
elements.flares = "#ffffff"
elements.ghosts = "#203080"       # repetition echoes
elements.accent = "#ff2060"       # harsh mode pulls the scope towards this
elements.flash_tint = "#6040ff"   # the fast phosphor's flash colour
elements.strobe = "#ffffff"       # strobe colour; its brightness is still set only by the FlashLimiter
elements.background = [0.002, 0.002, 0.004]   # the unlit glass: keep it very dark
```

Anything not set comes from `base`. Built-in palettes vary spotlight, spot-beam and sweep colours per hit
(accent / flash tint / beam); setting one of those elements draws it in exactly your colour.

## Scope gradient

```toml
scope.mode = "radial"     # solid | horizontal | vertical | radial | amplitude
scope.stops = [{ at = 0.0, color = "#1060ff" }, { at = 0.3, color = "#2050ff" }, { at = 0.8, color = "#a020ff" }]
```

- `horizontal`: left (0) → right (1). `vertical`: bottom (0) → top (1).
- `radial`: screen centre (0) → corners (1). The trace spans about 0..0.8 of that, so put the edge colour near 0.8.
- `amplitude`: the trace's distance from its centre line relative to its band (its largest swing this frame):
  quiet parts (0), peaks (1).
- 2–8 stops in ascending `at` order, each 0..1; equal positions make a hard edge. Colours are interpolated in
  linear RGB per beam segment, so glow and bloom pick them up.

| radial: blue centre → purple edges | horizontal 5-stop rainbow | amplitude: quiet blue → hot pink peaks |
|---|---|---|
| ![](img/phase13/radial.jpg) | ![](img/phase13/rainbow.jpg) | ![](img/phase13/amplitude.jpg) |

## Colour cycles

```toml
cycle.trigger = "drop"      # none | beat | bar | drop | impact | continuous
cycle.style = "rainbow"     # rainbow: rotate the hue; stops: step through `colors`
cycle.step_degrees = 60     # rainbow: degrees per step (1..360)
cycle.period_s = 8.0        # continuous: seconds per full cycle (≥ 0.5)
cycle.colors = ["#ff0000", "#00ff00", "#0000ff"]   # stops: 2..16 colours
cycle.target = "scope"      # scope (its colour and all gradient stops) | all (every element but background and strobe)
cycle.glide_ms = 120        # each step glides this long (0..2000; 0 = snap)
```

- **beat / bar**: every beat / downbeat of the beat clock. **drop**: once per drop (`DropStart` or the section
  turning into a drop; announcements within 4 s count as the same drop). **impact**: every big bass hit after a
  gap (`SubReturn`). **continuous**: rainbow turns 360° per period; stops runs through all colours per period.
- Rainbow keeps each colour's brightness and saturation and turns its hue (greys and white have no hue to turn).
- Stops replaces the target colours with the current colour, gliding between neighbours.

Two drops with `cycle.trigger = "drop"`, `step_degrees = 90` on the radial gradient (before drop 1, after it,
before drop 2, after it):

![](img/phase13/drops.jpg)

## Sound colours

```toml
[[color.presets.ice.sounds]]
sound = "kick"          # kick | snare | hat | bass | impact | drop | sweep | any
min_strength = 0.7      # only hits at least this strong (0..1)
color = "#88ccff"
target = "both"         # effects | scope | both
hold_ms = 150           # scope tint: hold (0..2000), then fade over ~150 ms
mix = 0.8               # scope tint strength (0..1)
```

- Which events: kick/snare/hat are those onsets and the pattern memory's hits of that stream; **bass** is kick
  (sub + bass) onsets, pattern kicks and impacts; **impact** is `SubReturn`; **drop** is `DropStart`; **sweep** is a
  sweeping sound (its sweep beams take the colour while it plays); **any** is every percussive onset and pattern hit.
- Rules are checked in order; the first rule that matches the sound and strength wins. Up to 16 rules.
- **effects**: everything that hit spawns (zigzags, lasers, flares, spotlights, spot beams, split lasers) is drawn
  in the colour. **scope**: the whole trace (gradient included) is tinted for `hold_ms`, then fades back; a newer
  matching hit replaces the tint. Strobes never change colour from a sound rule.

"Strong kicks light blue" on The Prodigy – Omen at 60.3 s (left: no preset; right: `docs/presets/kicks_light_blue.toml`;
the newest trace is light blue, the older phosphor still green):

![](img/phase13/kicks_omen.jpg)

Synthetic: a strong kick (its flare and the scope light blue; snares keep their palette spot beams), then 0.3 s later:

![](img/phase13/kicks_synthetic.jpg)

## Switching and validation

- Presets apply live (the panel saves, the visualiser calls `Director::set_config`), from the next frame: switching
  to another preset crossfades the element colours over 0.4 s (gradients switch at once); edits to the active
  preset (colours, gradient, cycle, rules) apply at once.
- `Config::validate` reports every problem with its exact path, e.g.
  `color.presets.ice.scope.stops[1].at must be in 0..1, is 1.5` or `color.preset: no preset named "icee"`.

## Previewing offline

```
osc-lab render <track> --at 60.3 --out f.png --preset docs/presets/ice.toml
cargo run --release -p osc-render --example phase13_preview -- target/phase13 [radial rainbow amplitude drops kicks]
```

`--preset` takes either a settings fragment with `[color.presets.<name>]` tables (its `color.preset`, or its only
preset, is shown) or one preset's body (named after the file). Examples: `docs/presets/`.

## What to look and listen for (feel)

- Radial / amplitude gradients on dense tracks: the persistence blends the colours; a stronger contrast between
  stops reads better than subtle ones.
- Drop-triggered rainbow: the colour should turn on the drop hit, not before; `glide_ms` 200–400 makes it a
  sweep rather than a cut.
- Kick tints: `hold_ms` 80–150 reads as "the kick is blue"; longer holds blur into the groove. Lower `mix` keeps
  the gradient visible under the tint.
