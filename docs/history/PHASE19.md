# Phase 19: stereoscopic 3D for the Cathedral

`cathedral.stereo` (`off`, the default; `X` goes round):
- `cross_eye`, `parallel`: two pictures side by side with their true proportions, for the bare eyes. On a 21:9 screen
  each is nearly square. `cross_eye` has them swapped.
- `side_by_side`, `top_bottom`: the same squeezed to half the width or height, for 3D projectors (BenQ W1070 at 1080p)
  and televisions, which stretch them again. Left eye left / on top.

`cathedral.stereo_strength` (0.05..5, `-` and `+`): 1 = things infinitely far away differ by 2.5 % of the picture's
width between the eyes (5.5 cm on a 100 inch screen, less than eyes are apart). `stereo_screen_m`: what is this far away
lies in the screen. The eyes' distance follows from the two: a giant's, so that a 40 m high church has depth at all.

## How it works
- `stereo.rs`: places, proportions, eyes. `View::for_eye` moves the eye and shifts the picture (no toe-in). The
  shift goes the way of the upscaler's jitter through the matrices, and `F.formation.z` tells shaders how far
  `F.cam_fwd` is off the true direction because of it.
- Two real pictures, one after the other. `CathedralRenderer::render` draws the second with an `Eye` that has changed places
  with the renderer's own state: uniforms, targets, histories, post chain, upscaler. The first is submitted before, because
  scene buffers are shared. Poses, debris, shadow maps and bounced light are worked out once.
- What decides how finely stones are drawn is `View::head`, between the eyes: both must see the same stones.
- **Flash safety:** each eye's picture has its own guard, which goes on from what the first one showed. The strobe still comes
  only from the FlashLimiter.

## Checked
- Off is byte for byte as before (five scenes, both looks, with an upscaler too).
- `tests/stereo.rs`: `parallel` and `cross_eye` have exactly the same two pictures, swapped, in both looks and upscaled:
  nothing of one eye leaks into the other. `tests/guard.rs`: switching modes never resets the flash guard.
- Not tried: real DLSS (one context per eye), the frame rate on the user's card, and the projector itself.
