# oscililiser

A real-time Windows audio visualiser for 90s rave, drum & bass and jungle, built to feel like an
**analog oscilloscope crossed with a Prodigy live show**. It captures whatever Windows is playing
(WASAPI loopback), works out what the music is doing (tempo, beat phase, kicks and snares, sub-bass glides, and
character traits like *jitter*, *flow*, *harshness*, build-ups and drops), and renders it as light on glass:
phosphor beams that bend with the reese, zigzags that spit off chopped amen breaks, delicate lasers on the hats,
and full-screen strobes that land on the drop. It can run fullscreen or as a thin glowing frame around your screen
while you work.

Status: early development. See [`docs/PLAN.md`](docs/PLAN.md) for the full plan and [`docs/history/SPIKES.md`](docs/history/SPIKES.md)
for Phase 0 feasibility results.

**3D:** `X` goes through cross-eye, parallel view, and side by side or top and bottom for 3D projectors; `-` and `+` change
the strength (Simple tab, or the Cathedral's own tab).

## The Cathedral

A second app in the same program: a giant Gothic church you walk around in, which plays the music. Every alcove has
its own lamp (any colour), light runs through the veins of the stone, and on drops the walls can fall or burst apart to
show vast worlds outside. Start it from the control panel's **Cathedral** tab, or with `oscililiser.exe --cathedral`
(it and the visualiser take turns). Left alone for a while, the camera tours by itself.

It has two looks (**LOOK** on the Cathedral tab, or `G`). **New**, the default, bounces light around the church, with
scanned materials, soft and contact shadows and lit haze. **Classic** is the 0.5.0 picture and is lighter on the GPU.

| Keys | |
|---|---|
| click · Esc | look with the mouse · release it (again: quit) |
| WASD / arrows · Space · Ctrl or C · Shift | walk · jump or up · down (flying) · run |
| V · T | walk / fly · tour on / off |
| 1–6 | hold a world: night, nebula, koi, aurora, undercity, armada (again: let go) |
| B · N · L | building whole / broken / auto · neon skeleton on / off / auto · strobe on / off |
| F11 or F · F1 · H | fullscreen · control panel · print the keys |
| U | NVIDIA DLSS on / off (RTX cards; also in the panel) |
| X, - and + | 3D: off, cross-eye, parallel view, side by side or top and bottom for 3D projectors; and its strength |
| G | new look / classic (0.5) look, until you quit |
| F3 or P · [ ] · I | frames per second on / off · sync-out delay · debug line |

| Controller (Xbox; PlayStation in brackets) | |
|---|---|
| left stick · click it | walk · run |
| right stick · click it | look · reactive worlds on / off |
| A (cross) · right trigger | jump · run |
| X (square) · Y (triangle) · left trigger | neon skeleton · walk / fly · building whole / broken / auto |
| LB RB · Menu · View | world before / after · tour · frames per second |
| D-pad down · up · left right | strobe on / off · 3D · 3D strength |

Flying with a controller is like an FPV drone (acro: nothing levels it). Left stick: up is throttle,
off in the middle, left and right turn it. Right stick: forward and back tip the nose, left and right roll. Right
trigger: boost. `Y` twice puts you back on your feet. With `cathedral.controller_fpv` off the sticks fly as they walk, A
goes up and B down. Keys and mouse always fly the plain way.

With it on, the drone's thrust, mass and camera angle are under that checkbox on the Cathedral tab. Its Betaflight rates
(`cathedral.drone_rc_rate`, `drone_super_rate`, `drone_expo`) and `controller_invert_y` (looking) are on the Advanced tab.

An RC radio plugged in by USB as a joystick (EdgeTX, OpenTX and most others) flies the drone too, with its throttle off at the
bottom. Raise the throttle from there to take off; `V` lands. On foot the right stick walks and the left one turns. Its first
four channels are taken as AETR: see `cathedral.radio_channels`, and `cathedral.radio` if it isn't recognised.

> **Photosensitivity warning:** this project produces flashing images. All strobes are rate-limited
> (default ≤3 flashes/second) and can be turned off entirely.

## Licence

GPL-3.0, see [LICENSE](LICENSE), with [permission to combine it with NVIDIA's DLSS SDK](LICENSE-EXCEPTION).

Windows releases with DLSS contain NVIDIA DLSS (`nvngx_dlss.dll`), which is NVIDIA's and under
[NVIDIA's licence](https://github.com/NVIDIA/DLSS/blob/main/LICENSE.txt), not the GPL. This repository holds none of it.

The Cathedral's scanned materials are from [Poly Haven](https://polyhaven.com), CC0; see
[the list and authors](crates/osc-cathedral-render/assets/materials/README.md).
