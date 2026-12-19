# Phase 4: character, sections and drops (first version)

Branch `phase-4-character`, off `phase-3-rhythm`. Written by the parallel agent while the PowerShell agent was down.

## What's in it

`crates/osc-analysis/src/character.rs` (new) fills every remaining `MusicState` field: `jitter`, `flow`, `harshness`,
`repetition`, `novelty`, `tension`, `section`, `section_time`. It also emits `DropStart`, `SubReturn`, `BreakdownStart`,
`BuildUpStart` and `SectionChange`. It is pure and deterministic, with no new config keys (it uses the existing
`[analysis.character]` and `[analysis.sections]`).

| Feature | How |
|---|---|
| jitter | drum activity (kicks and snares per beat, snare-onset strength) + onset density + IOI entropy on the 16th grid + off-grid onsets + onset-strength variance, over `window_s` |
| flow | rolling hats per beat + sub-pitch confidence (a melodic, pitched bass) + spectral stability (band vectors 0.1 s apart) + sustained energy |
| harshness | high-mid+presence over mid (dB, absolute) + spectral flatness + short-term LUFS (limiting and distortion) |
| repetition | bar-synchronous vector (onset pattern on 16 slots + band means) vs bars N−1, N−2, N−4 |
| novelty | last 4 bars vs the 4 before (Foote-style, 4-bar kernel), decaying spike |
| tension | rise of loudness and brightness over `phrase_bars`, rising snare density, doubled when the sub is absent |
| sections | sub presence (fast envelope, hysteresis, 60 ms confirm) + drums + tension + loudness: Intro → Groove ⇄ Breakdown/BuildUp → Drop. Sub back after ≥ `sub_return_min_bars` = `SubReturn`, plus `DropStart` when it ends a breakdown/build-up. Short silences mid-track are breakdowns; > 8 s of silence is a new intro. |

The jitter/flow/harshness formulas were chosen from a correlation study of candidate features against the rated sections
(script results in the commit message). **Caveat:** the 1–5 ratings in `testdata/annotations` are Claude's guesses from
the label notes (see their headers), not the user's own scores. Fitting hard to them would be circular, so only strong,
musically sensible signals were used and the weights are kept round. **Please re-rate a few sections by ear.**

## `osc-lab eval-character`

```
cargo run --release -p osc-lab -- eval-character --tracks testdata/tracks
```

Results on the 7 reference tracks:

| Metric | Result |
|---|---|
| jitter vs ratings (Spearman, 82 sections) | +0.36 |
| flow vs ratings | +0.29 (the first attempt, "few onsets + stability", was −0.10) |
| harshness vs ratings | +0.51 |
| sections: exact kind / low-vs-full energy class | 50% / 74% |
| drops: precision / recall (±1.5 s) | 38% / 28% |
| fixture `silence_drop` | SubReturn + DropStart within 0.15 s; sections groove → breakdown → drop correct |

Phase 3 eval is unchanged: BPM within ±1 on 7/7, mean beat F 0.901.

## Known weaknesses (next steps)

- **Modern brickwalled DnB drops** (Chase & Status) aren't detected. The sub never leaves during their build-ups, and the
  "drop" is a stripped impact (energy *dips*), so neither a sub return nor an energy jump marks it. An energy-jump detector
  was tried and removed: it fired on build-up entries (precision 36% vs 38%). Ideas: detect the riser + stop + impact
  pattern; or use novelty peaks on the beat grid plus a big change in kick pattern; or accept a "drop" at the first
  downbeat after a build-up ends.
- **Build-ups are rarely detected** (tension seldom reaches `buildup_tension`). The tension feature needs riser
  detection (rising centroid/flatness in the high bands over 4–8 bars), not just loudness slope.
- **Drops vs grooves**: annotated drops are often classed as groove (the biggest confusion, ~4 min across the set).
- Until this improves, `osc-lab render`/`direct` can keep using the annotations for sections (`--annotation`), and the
  Director's beat hold and drop window keep the strobes musical either way.

Also in this branch: the clippy `needless_range_loop` in `onset.rs` is fixed (no behaviour change; eval identical).
