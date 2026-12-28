# Real lights over DMX

oscililiser can play its light show on real DMX lights. Each real light copies one virtual light: its colour, its brightness
and, for moving heads, its aim.

The lights follow the visualiser. The Cathedral doesn't drive them.

## Setup
1. Plug in the USB-to-DMX adapter and connect the lights. Set a DMX address on each light.
2. In the control panel, open the **DMX** tab and tick **Send the show to my lights**. The adapter is found automatically; if that
   fails, pick its COM port.
3. Press **+ ADD** for each light, then set:
   - **Layout:** what each channel does. The layouts are common ones, so compare them with the light's manual ("DMX channel
     chart"). Set a channel you don't need to *always 0*. A shutter channel may need a fixed value to stay open.
   - **Channel:** the address you set on the light.
   - **Acts like:** the virtual light to copy. Several lights can copy the same one.
4. Start the visualiser and press **TEST** to hold a light at steady white.

Virtual lights that suit static lights: blinders, or spotlights (their aim is ignored). Washes are mostly very dim.

## Moving heads
- **Match the 9-channel layout to your manual.** Small wash heads come in two kinds: with the motor speed on channel 3 or on
  channel 8. The wrong one makes the head sluggish, mixes up the colours and may set off the light's own strobe. In 14-channel
  mode they are usually alike.
- **Check the directions.** Press **TEST**, then **UP**, **TO VIEWERS**, **LEFT** and **RIGHT**, in that order:
  1. *Up* isn't straight up: change tilt's **turn by**.
  2. *To viewers* points elsewhere: change pan's **turn by**. Pointing at the wall behind the screen, that is 180°.
  3. *To viewers* isn't level: change tilt's **range** (many small heads tilt 180° or 210°, not 270°). Higher number, less tilt.
  4. *Left* and *right* are swapped: tick pan's **reverse**.
- In the light's own menu, leave pan and tilt unreversed and at their full range (`Pan`, `TiL`, `PA54`, `Ti27` on some).
- With pan and tilt in the middle, the head should point straight up (or down, if it hangs). **Turn by** corrects which way it
  faces, **reverse** swaps the direction, and **only from … to …** keeps it off things it shouldn't hit.
- **Dimmer:** on many small heads the dimmer channel only dims from 8 to 134 and strobes by itself above that. Set the part that
  dims, or the light will flash outside the safety limits. If the manual says plain "0-255, 0-100 %", use 0 to 255, then press
  **TEST**: the light must stay steady. If it flashes, go back to 8 to 134.
- Colour wheels aren't supported: set that channel to its "open/white" value.

## Outputs
| `dmx.output` | For |
|---|---|
| `usb` | Plain adapters that show up as a serial (COM) port: FTDI or CH340 chips, "Open DMX" |
| `usb_pro` | ENTTEC DMX USB Pro and compatibles |
| `artnet`, `sacn` | Network nodes. One universe |

## Flash safety
The flash limits on the Simple tab also cover real lights: no light, nor all of them together, flashes more often than the limit.
Turning the rate limit off turns it off for real lights too. With strobes off, the limit always applies.

## If nothing happens
The status bar shows the latest message, and `visualiser.log` (beside `settings.toml`) all of them. "No USB DMX adapter found"
means Windows shows no FTDI or CH340 serial port: check Device Manager under *Ports (COM & LPT)*.
