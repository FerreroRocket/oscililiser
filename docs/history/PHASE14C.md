# Phase 14C: the scope-style vector renderer

The same `RigState` the stage pass draws as light through haze (docs/history/PHASE14A.md) can be drawn as **phosphor
vectors**: beam segments in the scope's own pipeline. They get the phosphor persistence (moving fixtures leave
trails), bloom, halation and the CRT curvature, as if the electron beam drew the light show.

Code: `crates/osc-render/src/vector.rs` (pure, unit-tested); one call in `gpu.rs` after the elements.
Previews: `crates/osc-render/examples/phase14_scope.rs`. Images: `docs/img/phase14/scope_*.jpg`, `hybrid_*.jpg`.

## Styles
| `rig.style` | stage pass (haze) | vectors |
|---|---|---|
| Stage | heads, washes, lasers | none |
| Hybrid | heads and washes (`StagePack::build(.., lasers = false)`, see `stage::stage_draws_lasers`) | lasers |
| Scope | not run | everything |
| Classic | not run | none (the rig is ignored) |

`vector::vector_parts(rig)` decides; nothing is drawn when `count == 0` or `master <= 0`.
`Renderer::vector_stats()` and `Renderer::stage_rays()` report what the last frame drew.

## Drawing
- **Projection:** `vector::Projector` is the pinhole camera of `rig.camera`, with the same basis as stage.wgsl
  (right = up × forward, so world +x is screen right). Lines are clipped in 3D (Liang–Barsky on view space) to
  the frame (+3 % margin), the near plane and the screen plane z = 0, and then projected. Lines stay straight under
  perspective, so pieces are exact.
- **Lasers:** each ray of `laser_rays` runs from the aperture to where it leaves the frame or lands on the screen
  (then it burns a dot there). It is drawn in up to 4 pieces whose brightness falls off as
  `0.12 + 0.88·exp(−s / 2.2 m)`. A pattern of n rays has each ray at `(6/n)^0.8` brightness (a 48-ray sheet reads
  dense, not 48× hotter). The aperture is a hot dot that flares when the pattern points at the viewer.
- **Heads and washes:** the two **silhouette edges**, solved analytically: the generators φ with
  `cos(φ − ψ) = tan(half)·(a·v)/ρ` (v from the eye to the lens). Between them run 1–6 faint **hatch** generators
  (one per 0.13 rad of beam angle), and the **footprint outline** where the generators land on the glass (the arcs
  where neighbouring generators both land, so a cone that is half on the screen gets half an ellipse). Cones end on
  the screen or after 6 m. If the eye is inside the beam there is no silhouette, so it draws a starburst of
  generators instead. Washes are dimmer and wider.
- **Lenses:** a small circle (3 cm, at least 2.5 px) and a hot dot, × (1 + 3·facing²).
- **Brightness** follows `beam.k` like the scope trace. Colour = fixture colour × intensity × `rig.master`.
  In edge mode the CRT's band mask applies as for any phosphor light.

## Segment budget
`MAX_VECTOR_SEGMENTS = 2048` per frame for the whole rig (a hard cap; the scope trace and elements are separate).
- Cone at full detail ≤ 53 segments (2 edges × 4 pieces, 6 hatch × 2, 24 outline, 8 lens circle + dot), reduced
  ≤ 20. Cones use full detail while they fit in half the budget (≤ 19 cones), otherwise reduced.
- Lasers share what is left. A ray costs pieces + 1 (screen dot): 4 pieces while they fit, then 3, 2, 1. After that,
  rays are thinned evenly per laser, and the kept ones are brightened by √(n/kept).
- Worst case: 24 lasers × 48 rays = 1152 rays → 1 piece, 1008 rays kept (42 per laser), ≤ 2048 segments. 24 wide washes → reduced
  detail, ≤ 480. The test rigs use 78–291.
- Cost: each segment is one instanced quad in the existing beam pass. Long laser lines are the fill cost
  (≈ 20 px wide × length). At 1080p the worst case is ~20 M fragments of the beam shader, a few ms on an MX450. The
  club rigs (~300 segments) cost well under 1 ms. The CPU build is allocation-free and O(segments).

## Previews
`WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless cargo run --release -p osc-render --example phase14_scope -- <dir> [truss fans tunnel wash motion edge clip] [--style scope|hybrid|classic|both]`

The test rigs are shared with `phase14_stage` (`examples/common/phase14_rigs.rs`). The rig is drawn on every frame
from 1.5 s before the capture, so the phosphor has history.

| file | what |
|---|---|
| `scope_truss.jpg` / `hybrid_truss.jpg` | 7 heads, back truss + forward pipe (Hybrid = the stage look, no lasers) |
| `scope_fans.jpg` / `hybrid_fans.jpg` | 3 floor fans × 24 rays over the audience |
| `scope_tunnel.jpg` / `hybrid_tunnel.jpg` | 36-ray tunnel aimed just off the camera: a cone of lines |
| `scope_wash.jpg` / `hybrid_wash.jpg` | 2 washes (footprint arcs on the glass) + 2 hard white beams |
| `*_motion_0..7.jpg`, `*_motion_sheet.jpg` | 8 frames 0.25 s apart: trails as heads pan; frames 5–7 show the starburst as the centre head sweeps through the eye |
| `scope_edge.jpg` / `hybrid_edge.jpg` | edge mode at `show.edge_intensity`, over a fake desktop |

**What to look for:** the lines should be crisp and thin, with lenses as small bright rings. Laser fans should
read as sheets that fade with distance. Cones should read as two edges with faint hatching. Moving fixtures
should leave a short phosphor smear (longer when `flow` is high, through `phosphor_tau_slow`).

**Notes and limits:**
- Many lines lift the CRT's wide halation/haze glow (background median 26 → ~58 of 255 on the truss). Halving
  the gains barely changes that because the tone curve is concave. It is the CRT look; lower `[render.post] haze`
  if it reads as a veil.
- Constants live at the top of `vector.rs`, like the Phase 6b element gains. They aren't in `config/default.toml`
  yet, so osc-core and the settings schema stay unchanged while 14D is in flight. If the Show tab (14E) wants them,
  promote them to a `[render.vector]` table.
- In Hybrid, a rig of lasers only shows no haze, because only heads and washes scatter in the stage pass.
