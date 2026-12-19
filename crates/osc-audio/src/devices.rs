//! Device choice for sync-out mode (Phase 10B), as pure logic over a device list so the startup checks
//! are unit-tested on any OS. The app fills [`DevInfo`] from cpal and turns a [`PlanError`] into a
//! friendly message.

/// One audio endpoint as the host reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevInfo {
    /// Friendly name, e.g. "CABLE Input (VB-Audio Virtual Cable)".
    pub name: String,
    /// A playback (render) endpoint: can be captured through its loopback.
    pub playback: bool,
    /// A recording (capture) endpoint.
    pub recording: bool,
}

/// How the cable is captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureKind {
    /// A recording endpoint ("CABLE Output"): a continuous stream, silence included.
    Recording,
    /// The loopback of a playback endpoint ("CABLE Input"): no packets while nothing plays.
    Loopback,
}

/// The devices to use, as indices into the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// The cable endpoint to capture.
    pub capture: usize,
    /// Recording endpoint or loopback.
    pub kind: CaptureKind,
    /// The real speakers to play to.
    pub output: usize,
    /// Whether Windows' default output is the cable (it should be, or nothing reaches the cable).
    pub default_is_cable: bool,
}

/// Why sync-out can't start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    /// No device matches the capture name: the virtual cable isn't installed (fall back to loopback).
    CableMissing,
    /// The chosen output is the cable itself (or another end of it): playing there would loop.
    /// `from_default`: it was picked because it is Windows' default output.
    OutputIsCable { name: String, from_default: bool },
    /// No playback device matches the output name.
    OutputNotFound { wanted: String },
    /// No output name given and there is no default output device.
    NoOutput,
}

fn contains_ci(hay: &str, needle: &str) -> bool {
    !needle.is_empty() && hay.to_lowercase().contains(&needle.to_lowercase())
}

/// The text in the last parentheses of a device name: Windows' "endpoint (driver)" naming.
fn driver_tag(name: &str) -> Option<&str> {
    let open = name.rfind('(')?;
    let close = name[open..].find(')')? + open;
    Some(&name[open + 1..close]).filter(|t| !t.trim().is_empty())
}

/// Choose the capture and output devices. `capture` / `output` are case-insensitive name substrings
/// (`output` empty = `default_output`, the system default playback device).
pub fn plan(
    devs: &[DevInfo],
    default_output: Option<usize>,
    capture: &str,
    output: &str,
) -> Result<Plan, PlanError> {
    let matches = |i: &usize| contains_ci(&devs[*i].name, capture);
    let all = 0..devs.len();
    let (cap, kind) = all
        .clone()
        .filter(matches)
        .find(|&i| devs[i].recording)
        .map(|i| (i, CaptureKind::Recording))
        .or_else(|| {
            all.clone()
                .filter(matches)
                .find(|&i| devs[i].playback)
                .map(|i| (i, CaptureKind::Loopback))
        })
        .ok_or(PlanError::CableMissing)?;
    // Any end of the cable counts as the cable: "CABLE Input" plays into "CABLE Output". Ends of one
    // cable share the driver tag in parentheses, e.g. "(VB-Audio Virtual Cable)".
    let tag = driver_tag(&devs[cap].name).filter(|t| contains_ci(t, "cable"));
    let is_cable = |i: usize| {
        i == cap
            || contains_ci(&devs[i].name, capture)
            || tag.is_some_and(|t| driver_tag(&devs[i].name) == Some(t))
    };
    let out = if output.trim().is_empty() {
        let d = default_output.ok_or(PlanError::NoOutput)?;
        if is_cable(d) {
            return Err(PlanError::OutputIsCable {
                name: devs[d].name.clone(),
                from_default: true,
            });
        }
        d
    } else {
        let named: Vec<usize> = all
            .clone()
            .filter(|&i| devs[i].playback && contains_ci(&devs[i].name, output.trim()))
            .collect();
        match named.iter().find(|&&i| !is_cable(i)) {
            Some(&i) => i,
            None => match named.first() {
                Some(&i) => {
                    return Err(PlanError::OutputIsCable {
                        name: devs[i].name.clone(),
                        from_default: false,
                    });
                }
                None => {
                    return Err(PlanError::OutputNotFound {
                        wanted: output.trim().to_owned(),
                    });
                }
            },
        }
    };
    Ok(Plan {
        capture: cap,
        kind,
        output: out,
        default_is_cable: default_output.is_some_and(is_cable),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(name: &str, playback: bool) -> DevInfo {
        DevInfo {
            name: name.into(),
            playback,
            recording: !playback,
        }
    }

    fn list() -> Vec<DevInfo> {
        vec![
            dev("Speakers (Realtek(R) Audio)", true),
            dev("CABLE Input (VB-Audio Virtual Cable)", true),
            dev("Headphones (WH-1000XM4 Stereo)", true),
            dev("Microphone Array (Realtek(R) Audio)", false),
            dev("CABLE Output (VB-Audio Virtual Cable)", false),
        ]
    }

    #[test]
    fn prefers_the_recording_end_and_named_speakers() {
        let p = plan(&list(), Some(1), "cable", "speakers").unwrap();
        assert_eq!(p.capture, 4);
        assert_eq!(p.kind, CaptureKind::Recording);
        assert_eq!(p.output, 0);
        assert!(p.default_is_cable);
    }

    #[test]
    fn loopback_when_only_the_playback_end_matches() {
        let p = plan(&list(), Some(1), "CABLE Input", "wh-1000").unwrap();
        assert_eq!((p.capture, p.kind, p.output), (1, CaptureKind::Loopback, 2));
    }

    #[test]
    fn default_output_used_when_it_is_not_the_cable() {
        let p = plan(&list(), Some(0), "CABLE", "").unwrap();
        assert_eq!(p.output, 0);
        assert!(!p.default_is_cable);
    }

    #[test]
    fn refuses_to_play_into_the_cable() {
        assert_eq!(
            plan(&list(), Some(1), "CABLE", ""),
            Err(PlanError::OutputIsCable {
                name: "CABLE Input (VB-Audio Virtual Cable)".into(),
                from_default: true
            })
        );
        assert_eq!(
            plan(&list(), Some(0), "CABLE", "cable input"),
            Err(PlanError::OutputIsCable {
                name: "CABLE Input (VB-Audio Virtual Cable)".into(),
                from_default: false
            })
        );
        // Capturing by a narrower name still treats the cable's playback end as the loop.
        let devs = list();
        let p = plan(&devs, Some(0), "CABLE Output", "VB-Audio");
        assert!(matches!(p, Err(PlanError::OutputIsCable { .. })), "{p:?}");
    }

    #[test]
    fn missing_cable_and_unknown_output() {
        let devs: Vec<DevInfo> = list()
            .into_iter()
            .filter(|d| !d.name.contains("CABLE"))
            .collect();
        assert_eq!(
            plan(&devs, Some(0), "CABLE", ""),
            Err(PlanError::CableMissing)
        );
        assert_eq!(
            plan(&list(), Some(1), "CABLE", "monitor"),
            Err(PlanError::OutputNotFound {
                wanted: "monitor".into()
            })
        );
        assert_eq!(plan(&list(), None, "CABLE", ""), Err(PlanError::NoOutput));
    }
}
