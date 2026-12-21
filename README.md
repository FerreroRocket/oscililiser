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

> **Photosensitivity warning:** this project produces flashing images. All strobes are rate-limited
> (default ≤3 flashes/second) and can be turned off entirely.

## Licence

GPL-3.0, see [LICENSE](LICENSE).
