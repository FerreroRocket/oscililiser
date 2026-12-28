## New in 0.9.1: moving heads that point the right way
- **A layout for more moving heads:** small wash heads with the motor speed on channel 3 in 9-channel mode now have their own layout. With the old one, such a head turned sluggishly, showed the wrong colours and could set off its own strobe. If your light's manual lists "Pan&Tilt Speed" third, choose **RGBW moving head, speed on 3 · 9 ch** on the DMX tab. A light you already set up keeps its old layout until you change it.
- **Aiming test:** while **TEST** is on, point the head **UP**, **TO VIEWERS**, **LEFT** or **RIGHT** and correct its direction and range right there. How to: https://github.com/FerreroRocket/oscililiser/blob/release/docs/DMX.md
- **Steadier USB signal:** a little more time between DMX updates, so that one can't cut off the one before it.
- **The Undercity with reactive worlds** no longer freezes on PCs without a proper graphics card. It looks the same as before.
- These DMX changes haven't been tried on a real light yet. The layout beyond the speed channel follows similar lights, so check it against your manual.
- The flash safety limits are unchanged.

## New in 0.9.0: real DMX lights and busier lasers
- **Real stage lights over DMX:** the new **DMX** tab sends the show to static lights and moving heads, up to 64 of them. Each one copies a virtual light you pick: its colour, its brightness and, for moving heads, where it points. Several can copy the same one.
- **Outputs:** plain USB-to-DMX adapters that show up as a COM port, ENTTEC DMX USB Pro types, and Art-Net or sACN over the network. Setup guide: https://github.com/FerreroRocket/oscililiser/blob/release/docs/DMX.md
- **DMX is new and has only been tested with simulated receivers.** Check each light's channel layout against its manual, and use **TEST** to find it. Colour wheels aren't supported. The lights follow the visualiser, not the Cathedral.
- **Lasers play more:** they are lit about a third of the time instead of a fifth, with four new moves: slow liquid sheets in breakdowns, the bass drawn as a wave of light, a scissor and a roll. Too busy? Raise `show.desk.laser_beats` and `laser_support_beats` in the Advanced tab.
- The flash safety limits are unchanged, and cover the real lights too: each lamp and the whole room.

## New in 0.8.6: explosions on the beat
- **The Cathedral bursts on the drop.** Loose stone is flying about 150 ms after the hit; before, it took about half a second. Both looks are quicker.
- **Every detected drop explodes.** Some used to crumble slowly or hardly break the church at all.
- **The show's own bursts land on phrase starts** (16, 24 and 32 bars into a drop), so the church is whole again for a drop that comes 16 bars after the last one.
- If a drop hits while the church is already partly open, its burst still looks weaker.
- The flash safety limits are unchanged.

## New in 0.8.5: 3D, controllers and an FPV drone
- **Stereoscopic 3D** in the visualiser and the Cathedral: cross-eye and parallel view for the bare eyes, side by side and top and bottom for 3D projectors and televisions. A strength slider goes from barely there to far too much. In the Cathedral, `X` changes the mode and `-` and `+` the strength. It's off by default.
- **Controllers in the Cathedral:** plug in an Xbox, PlayStation or most other pads to walk and look around, change the world and break the building. `H` prints the buttons.
- **Fly it like an FPV drone:** press `Y` for real acro flying, with gravity, momentum, flips and Betaflight rates (960 degrees a second to start with). Thrust, mass (tiny whoop to 5") and camera angle are on the Cathedral tab. Prefer plain flying? Untick **Pad flies like an FPV drone**.
- **RC radios too:** connect an EdgeTX or OpenTX radio by USB in joystick mode and raise the throttle to take off; `V` lands. If a stick does the wrong thing, change `radio_channels` on the Advanced tab.
- With 3D off and no controller, everything looks and works as in 0.8.0.
- The flash safety limits are unchanged, and cover 3D too.

## New in 0.8.0: NVIDIA DLSS in the Cathedral
- **DLSS upscaling** for NVIDIA RTX cards: the church is drawn smaller and DLSS rebuilds it at your screen's size. Switch it on in the panel's Cathedral tab, or press `U` inside. It's off by default.
- **Faster:** in a benchmark on an RTX 4060 Ti at 3440x1440, about 20 % more frames per second, 25 % with reactive worlds, and the slowest moments improved most.
- **Neon lines and floor reflections stay sharp and steady:** they are drawn at full size, over DLSS's picture.
- It works together with the adaptive resolution and its frame rate target.
- The picture may stop for a few seconds the first time DLSS starts.
- Without DLSS, or without an RTX card, the Cathedral looks as in 0.7.0.
- The flash safety limits are unchanged, and cover DLSS too.

## New in 0.7.0: reactive worlds
- **The worlds outside the Cathedral dance too.** Tick **REACTIVE WORLDS** on the Cathedral tab, or press `R` inside. It's off by default.
- **The land changes shape with the music:** hills, mountains, canyons, rings and spirals rise and turn, change colour and send out waves of light. It plays its own part rather than copying the church.
- **Skies with real depth:** clouds you look into, lit from inside by the music, with rocks drifting through them and passing overhead.
- **The Undercity plays along:** its buildings pump and lean, and their windows light up with the music.
- **Two sliders:** LAND WAVES sets how high the land rises, BLDG WOBBLE how far the Undercity's buildings move. Both go from 0 to 200 %.
- It asks more of your graphics card while it's on. With it off, the Cathedral looks and runs as in 0.6.1.
- The flash safety limits are unchanged, and cover the reactive worlds too.

## New in 0.6.1: a faster Cathedral
- **The new look runs faster, with exactly the same picture.** On a PC with an RTX 4060 Ti at 3440x1440: about 70 to 80 fps inside the church (with occasional dips to 65) and 110 to 130 once it has broken away. 0.6.0 ran at 65 to 110 there.

## New in 0.6.0: the Cathedral's new look
- **A new look for the Cathedral** (now the default): light bounces around the church, scanned stone, marble, metal and wood, soft and contact shadows, lit haze and a film-like picture.
- **It breaks like stone:** ragged edges that follow the masonry, bricks and grit that fall and bounce, and dust that hangs in the light. Drops still blow it apart; at other times it crumbles slowly under its own weight.
- **Prefer the old one?** Pick Classic under LOOK on the Cathedral tab, or press `G` to switch while you're inside. Classic looks and moves as in 0.5.0.
- The new look needs more from your graphics card: about 65 to 110 fps depending on the scene on a PC (RTX 4060 Ti) where Classic runs at 140 to 180. If it stutters, lower Quality or pick Classic.
- The flash safety limits are unchanged, and cover both looks.

## New in 0.5.0: the Cathedral
A second app in the same program: a giant Gothic church you walk around in, which plays the music. Start it from the panel's **Cathedral** tab (it and the visualiser take turns).
- **A light show in stone:** every alcove has its own lamp in any colour, light runs through the veins of the stone, and quiet parts are lit by moonlight through the stained glass.
- **It breaks apart with the music:** panels crumble away and leave the stone skeleton, whole buildings burst on drops and come back together, and neon can run over every edge.
- **Six worlds outside:** night sky, nebula, koi, aurora over a meadow, the Undercity (a smugglers' town inside a giant skull) and an armada.
- **A living floor** that sinks into the meadow, turns to neon or dances.
- **Walk, fly or leave it alone:** WASD and the mouse, `V` to fly; after a while the camera tours by itself. `H` prints all the keys.
- **F11** for full screen at your monitor's own resolution, **F3** for the frame rate.
- If it runs slowly, lower Quality on the Cathedral tab.
- The flash safety limits are unchanged, and cover the Cathedral too.

## New in 0.4.0: better drops, busier blinders, and Oscilliscape
- **Drops in loud, busy tracks:** drops that come after the low end cuts out are now caught, even when the rest of the mix never gets quieter. On our eight test tracks, 17 of 22 marked drops are found (before: 5), with 5 false ones (before: 9). Some are still missed, and none are reported in a song's first 20 bars.
- **Blinders play along:** quick runs from lamp to lamp on fast hits, patterns on the kick and snare, and every lamp together on drops. They rest in calm music. Too busy? Raise `show.desk.blinder_rest_bars` in the Advanced tab.
- **Cleaner blinders:** a smooth glow with a clear lamp and crisp star points, instead of a dotted haze.
- **Blinder colour:** Blinders have their own swatch in the Colours tab. Until you set it, they keep following the Spotlights colour.
- **Oscilliscape (experimental):** a new style with a tangled XY-scope orb for each part of the music: bass, kick, snare, hats, vocal, lead and pads. They change shape and size with the beat, and link up with lightning on harsh parts and soft ribbons on gentle ones. Pick it in the Simple or Show tab. It's still being worked on: its look and settings may change, and vocals and lead aren't always told apart.
- **Twinkly tree** (off by default): `[tree]` in the settings streams the light show to Twinkly lights on your network. Tested against a simulated device only.
- The flash safety limits are unchanged, and cover the blinder runs, the lightning and the orbs' beat flashes.

## New in 0.3.1: more lights
- **Add more than 24 lights:** the Show tab no longer stops you at 24. The total still reads "N / 24", because 24 is the recommended maximum; above it the number turns amber and big rigs may run slower. If it stutters, use Low quality.
- Each position still takes at most 12 of a kind.
- The flash safety limits are unchanged, and apply to big rigs too.

## New in 0.3.0: the light show
The flashing effects are now a full **light show**, run by a virtual lighting operator that follows the music.
- **A persistent rig:** moving-head spotlights, laser projectors, flash lamps and wash lights sit in 3D in front of the screen. The stage stays dark until the music lights it; lasers converge, separate and split as individual beams.
- **Choreography:** each section gets its own look. Builds speed up, there's a blackout just before each drop, and everything explodes on the drop. Breakdowns stay calm. Looks change every 8–16 bars and never repeat back-to-back.
- **Four styles:**
  - **Stage** (new default): real beams through drifting haze, with perspective and lens glare.
  - **Hybrid:** haze plus phosphor-line lasers.
  - **Scope:** the whole rig drawn as oscilloscope vectors.
  - **Classic:** the old effects.
- **Pick where the lights go:** the Show tab has a stage diagram where you set how many spotlights, lasers, flash lamps and washes hang on the top truss, the front truss, the floor and the side towers (up to 24). Minimal, Club and Arena are quick-fill presets.
- **Locked to the beat:** spotlight moves start on the beat grid, land on the beat and hold still; lights come on the frame of the hit. Floor spotlights answer the kick through the fog.
- **Flash lamps:** the twinkly straight-on spotlights are back, now in 3D with fog glow. They share the strobe's flash budget and never flash with strobe off.
- **A Show tab** to pick the style and set movement, energy, fog, edge-mode intensity and quality. The Medium quality target is an MX450 at 1080p60.
- **Flash safety:** beams swinging into the camera count as flashes for the photosensitivity limiter.

## New in 0.2.0: custom colour presets
The control panel has a new **Colours** tab where you can build your own presets:
- Set a colour for every element: scope, lasers, spotlights, spot beams, sweeps, flares, strobe and more.
- Put a gradient on the oscilloscope: left→right, bottom→top, centre→edges, or by amplitude.
- Cycle the colours on every beat, bar, drop or impact, or continuously. Use rainbow hue steps or your own list of colours.
- Colour sounds with rules, e.g. strong kicks turn light blue (effects, scope tint, or both).

---

**oscililiser** is a real-time Windows audio visualiser for 90s rave, drum & bass and jungle, styled as an analog oscilloscope crossed with a Prodigy live show.

## Download
- **`oscililiser-<version>-setup.exe`** is the installer. It installs for the current user and doesn't need admin rights. It adds a Start menu shortcut, an optional desktop shortcut, and an uninstaller.
- **`oscililiser-<version>-portable.zip`** is the portable version. Unzip it anywhere and run `oscililiser.exe`.

Windows may show a SmartScreen warning because the build isn't code-signed. Click **More info → Run anyway**.

## What's in it
- **Analysis:** live loopback of whatever your PC is playing (beat, bass, drops, sweeps and impacts).
- **Visuals:** phosphor beams, CRT glow, lasers, spotlights, spot beams, sweeping beams and full-screen flashes.
- **Display modes:** fullscreen, edge-of-screen overlay (you keep working underneath), and windowed.
- **Sync-out mode:** delays your audio slightly so every effect lands exactly on the sound. It needs the free VB-Audio Virtual Cable.
- **Control panel:** a Windows 98 × green CRT panel with a Simple tab and an Advanced tab.

## ⚠ Photosensitivity
This program produces flashing light. Flash limits are on by default: at most 3 flashes per second, and brightness and area are capped. Turning them off is **not recommended** if anyone watching may be photosensitive.

This is a pre-release.
