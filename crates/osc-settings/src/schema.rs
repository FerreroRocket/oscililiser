//! `schema()`: every key of `config/default.toml` with its help text, read from the file's comments.
//!
//! A small line parser (the file is plain `key = value  # comment` TOML) rather than a full TOML editor:
//! - a key's help is its trailing comment, then the comment lines directly above it (no blank line between);
//! - an *indented* comment-only line right under a key with a trailing comment continues that comment
//!   (e.g. the `# [kick, snare, hat, other]` under `priority_weights`);
//! - a section's help is the trailing comment on its `[header]`, else the comment lines directly above it;
//! - `# ----- name` separator lines are decoration and ignored.
//!
//! Values come from the parsed TOML, not from this parser.

use crate::Setting;
use std::collections::{HashMap, HashSet};

/// Keys whose change needs the visualiser restarted. Everything else is applied live by osc-app:
/// - `analysis.*` (except the sizes below) rebuild the Analyzer on its thread (brief state reset);
/// - `director.*`, `flash.*`, `palettes.*`, `render.*` (except below), `display.edge.intensity_cap` go
///   through `Director::set_config` (the renderer's post/palette/beam values come in the SceneParams);
/// - `audio.latency_offset_ms` and `audio.sync_out.delay_ms` are set directly;
/// - `audio.silence_*` are analysis inputs (Analyzer rebuild).
pub fn needs_restart(path: &str) -> bool {
    const EXACT: &[&str] = &[
        // FFT and hop sizes: the Analyzer's buffers, the analysis thread's hop clock.
        "analysis.fft_size",
        "analysis.hop_size",
        "analysis.bass_fft_size",
        "analysis.sweeps.bass_fft_size",
        // Capture: the cpal stream is opened once.
        "audio.device",
        "audio.capture_buffer_ms",
        // Window / surface: created once.
        "display.mode",
        "display.monitor",
        "display.present_mode",
        "display.frame_latency",
        "display.max_fps",
        // Renderer pipelines are built with these.
        "render.bloom_levels",
        "render.hot_reload_shaders",
        // The Cathedral's window is created once (F11 toggles it while running).
        "cathedral.fullscreen",
    ];
    if EXACT.contains(&path) || path.starts_with("hotkeys.") {
        return true;
    }
    // Sync-out: devices, buffers and the delay line's parameters are fixed when the streams open;
    // only the delay D can move live.
    path.starts_with("audio.sync_out.") && path != "audio.sync_out.delay_ms"
}

/// Split a line into code and trailing comment (`#` outside strings).
fn split_comment(line: &str) -> (&str, Option<&str>) {
    let mut in_basic = false;
    let mut in_literal = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if in_basic {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_basic = false,
                _ => {}
            }
            continue;
        }
        if in_literal {
            if c == '\'' {
                in_literal = false;
            }
            continue;
        }
        match c {
            '"' => in_basic = true,
            '\'' => in_literal = true,
            '#' => return (&line[..i], Some(line[i + 1..].trim())),
            _ => {}
        }
    }
    (line, None)
}

fn is_separator(comment: &str) -> bool {
    comment.starts_with("---")
}

/// Bracket depth change of a value fragment (outside strings), for multi-line arrays.
fn bracket_delta(code: &str) -> i32 {
    let mut d = 0;
    let mut in_str: Option<char> = None;
    for c in code.chars() {
        match in_str {
            Some(q) if c == q => in_str = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => in_str = Some(c),
                '[' | '{' => d += 1,
                ']' | '}' => d -= 1,
                _ => {}
            },
        }
    }
    d
}

fn unquote(key: &str) -> &str {
    let k = key.trim();
    k.strip_prefix('"')
        .and_then(|k| k.strip_suffix('"'))
        .unwrap_or(k)
}

fn join_help(trailing: Option<&str>, above: &[String]) -> String {
    let above = above.join(" ");
    let mut parts: Vec<&str> = Vec::new();
    if let Some(t) = trailing.filter(|t| !t.is_empty()) {
        parts.push(t);
    }
    if !above.is_empty() {
        parts.push(&above);
    }
    parts.join("\n")
}

/// The value at a dotted path.
pub(crate) fn lookup<'a>(table: &'a toml::Table, path: &str) -> Option<&'a toml::Value> {
    let mut parts = path.split('.');
    let mut v = table.get(parts.next()?)?;
    for p in parts {
        v = v.as_table()?.get(p)?;
    }
    Some(v)
}

fn split_path(path: &str) -> (String, String) {
    match path.rsplit_once('.') {
        Some((s, k)) => (s.to_owned(), k.to_owned()),
        None => (String::new(), path.to_owned()),
    }
}

/// Parse `text` (the default config with its comments); values from `defaults` (the same text parsed).
pub(crate) fn parse(text: &str, defaults: &toml::Table) -> Result<Vec<Setting>, String> {
    let mut out: Vec<Setting> = Vec::new();
    let mut section = String::new();
    let mut in_array_table = false;
    let mut section_help: HashMap<String, String> = HashMap::new();
    let mut seen_arrays: HashSet<String> = HashSet::new();
    let mut pending: Vec<String> = Vec::new();
    let mut last_key: Option<usize> = None;
    let mut open_brackets = 0i32;

    for (n, line) in text.lines().enumerate() {
        let (code, comment) = split_comment(line);
        if open_brackets > 0 {
            // Continuation of a multi-line value.
            open_brackets += bracket_delta(code);
            continue;
        }
        let trimmed = code.trim();
        if trimmed.is_empty() {
            match comment {
                None => {
                    pending.clear();
                    last_key = None;
                }
                Some(c) if is_separator(c) => {}
                Some(c) => {
                    let indented = line.starts_with([' ', '\t']);
                    match last_key {
                        Some(i) if indented && pending.is_empty() => {
                            let h = &mut out[i].help;
                            if !h.is_empty() {
                                h.push(' ');
                            }
                            h.push_str(c);
                        }
                        _ => {
                            pending.push(c.to_owned());
                            last_key = None;
                        }
                    }
                }
            }
            continue;
        }
        if let Some(inner) = trimmed.strip_prefix("[[") {
            let path = inner
                .strip_suffix("]]")
                .ok_or_else(|| format!("line {}: bad array-of-tables header", n + 1))?
                .trim()
                .to_owned();
            in_array_table = true;
            if seen_arrays.insert(path.clone()) {
                let default = lookup(defaults, &path)
                    .ok_or_else(|| format!("{path}: not in the parsed defaults"))?
                    .clone();
                let (sec, key) = split_path(&path);
                out.push(Setting {
                    restart: needs_restart(&path),
                    help: join_help(comment, &pending),
                    path,
                    section: sec,
                    key,
                    default,
                    section_help: String::new(),
                });
            }
            pending.clear();
            last_key = None;
            continue;
        }
        if let Some(inner) = trimmed.strip_prefix('[') {
            let path = inner
                .strip_suffix(']')
                .ok_or_else(|| format!("line {}: bad table header", n + 1))?
                .trim()
                .to_owned();
            in_array_table = false;
            let help = join_help(comment, &pending);
            if !help.is_empty() {
                section_help.entry(path.clone()).or_insert(help);
            }
            section = path;
            pending.clear();
            last_key = None;
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            return Err(format!("line {}: expected key = value", n + 1));
        };
        open_brackets = bracket_delta(value).max(0);
        if in_array_table {
            pending.clear();
            last_key = None;
            continue;
        }
        let key = unquote(key).to_owned();
        let path = if section.is_empty() {
            key.clone()
        } else {
            format!("{section}.{key}")
        };
        let default = lookup(defaults, &path)
            .ok_or_else(|| format!("{path}: not in the parsed defaults"))?
            .clone();
        out.push(Setting {
            restart: needs_restart(&path),
            help: join_help(comment, &pending),
            section: section.clone(),
            key,
            path,
            default,
            section_help: String::new(),
        });
        pending.clear();
        last_key = comment.is_some().then_some(out.len() - 1);
    }
    for s in &mut out {
        s.section_help = section_help.get(&s.section).cloned().unwrap_or_default();
    }
    Ok(out)
}
