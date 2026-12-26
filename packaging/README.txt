oscililiser - real-time audio visualiser (analog oscilloscope x 90s rave show)

Run oscililiser.exe. It opens the control panel; press START to launch the
visualiser. While the visualiser is running, press F1 to bring the panel back.

THE CATHEDRAL: a church you can walk around in, that plays the music. Open the
panel's Cathedral tab and press ENTER THE CATHEDRAL (it stops the visualiser).
Click to look with the mouse, Esc to release it (again to quit), WASD to walk,
F3 (or P) shows the frame rate, G switches between the new and classic look,
R turns reactive worlds on and off (the landscape outside dances with the music),
U turns NVIDIA DLSS on and off, X goes through the 3D modes (- and + strength; the visualiser has them too), H prints all the keys. Alcove lamp colours are set on the same tab.

DLSS (RTX cards) draws fewer pixels and rebuilds the full size; AUTO-SCALE TO picks
how many. Contains NVIDIA DLSS (see licenses).

REAL LIGHTS (DMX): open the panel's DMX tab, tick "Send the show to my lights", add
your lights and choose which virtual light each one copies. They follow the
visualiser, not the Cathedral. See docs/DMX.md in the repository.

Settings are saved to %APPDATA%\oscililiser\settings.toml (only what you change).

PHOTOSENSITIVITY WARNING: this program produces flashing light. Flash limits are
on by default (at most 3 flashes per second, capped brightness). Turning them off
is not recommended if anyone watching may be photosensitive.

Sync-out mode (visuals exactly on time) needs the free VB-Audio Virtual Cable:
set "CABLE Input" as the Windows output, then enable Sync-out in the panel and
pick your real speakers. See docs/SYNC_OUT.md in the repository.

Command line (from a terminal):
  oscililiser.exe --list-devices
  oscililiser.exe --cathedral [--fullscreen | --windowed]
  oscililiser.exe --edge | --fullscreen | --windowed | --sync-out --output "Speakers"

Source and issues: https://github.com/FerreroRocket/oscililiser

CONTROLLER (Cathedral; Xbox, PlayStation and most others): left stick walks
(click it to run), right stick looks, A jumps, Y flies, left
trigger breaks the building, LB and RB change the world, Menu starts the tour,
D-pad down turns the strobe off and on. H prints the rest.
Flying is like an FPV drone: left stick throttle (off in the middle) and turn,
right stick pitch and roll, right trigger boost. Y twice puts you back on your feet. For plain
flying (A up, B down) turn off "Pad flies like an FPV drone" in the control
panel (Cathedral tab). The drone's thrust, mass and camera angle are under it.

RC RADIO (Cathedral): plug it in by USB and choose joystick on it. Raise the
throttle from the bottom to take off; V lands. If a stick does the wrong thing,
set cathedral.radio_channels on the Advanced tab (AETR, TAER, ...; a small
letter reverses a channel). If it is taken for a game controller, set
cathedral.radio to yes.
