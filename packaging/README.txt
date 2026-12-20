oscililiser - real-time audio visualiser (analog oscilloscope x 90s rave show)

Run oscililiser.exe. It opens the control panel; press START to launch the
visualiser. While the visualiser is running, press F1 to bring the panel back.

Settings are saved to %APPDATA%\oscililiser\settings.toml (only what you change).

PHOTOSENSITIVITY WARNING: this program produces flashing light. Flash limits are
on by default (at most 3 flashes per second, capped brightness). Turning them off
is not recommended if anyone watching may be photosensitive.

Sync-out mode (visuals exactly on time) needs the free VB-Audio Virtual Cable:
set "CABLE Input" as the Windows output, then enable Sync-out in the panel and
pick your real speakers. See docs/SYNC_OUT.md in the repository.

Command line (from a terminal):
  oscililiser.exe --list-devices
  oscililiser.exe --edge | --fullscreen | --windowed | --sync-out --output "Speakers"

Source and issues: https://github.com/FerreroRocket/oscililiser
