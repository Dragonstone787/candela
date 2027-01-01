//! Equalizer APO's text files (description 3.1, 4.1, 5.1, 6.1): `config.txt`
//! with every file it includes ([`load`]), then, for one sound device, what of
//! it applies there translated into Candela's effects ([`run`]). Peace's
//! current state is one of those includes (`peace.txt`, 3.2); an AutoEq file
//! is the same text without device lines.
//!
//! Commands are read as Equalizer APO reads them: in file order, an included
//! file in place, its channel selection and device state ending with it.
//! Expressions are never evaluated (11): an `If` block and a line with an
//! inline expression are listed as left out, whatever branch Equalizer APO
//! would take. Includes stop at [`MAX_DEPTH`] levels and [`MAX_FILES`] files,
//! and a file that includes itself (directly or not) is a loop, reported; the
//! rest is read on.

use super::filters::{self, Made, Read};
use super::model::Chain;
use std::path::{Path, PathBuf};

/// Deepest include read (8: Equalizer APO's own limit is 100).
pub(super) const MAX_DEPTH: usize = 16;
/// Most files read for one `config.txt` (8).
pub(super) const MAX_FILES: usize = 64;

/// A line of a file, or an include with what it read.
#[derive(Debug)]
pub(super) enum Stmt {
    Line { at: String, text: String },
    Include { at: String, text: String, body: Result<Vec<Stmt>, String> },
}

/// A file with its includes, read.
#[derive(Debug)]
pub(super) struct Script {
    pub stmts: Vec<Stmt>,
    /// Files read, the first one included.
    pub files: usize,
}

/// A line's command and its parameters; `None` for a comment, a blank line, a
/// line without a colon.
fn command(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with('#') {
        return None;
    }
    let (cmd, params) = t.split_once(':')?;
    Some((cmd.trim(), params))
}

/// Reads `path` and every file it includes, with `read` (the file's bytes).
/// `Err` when `path` itself can't be read or isn't text.
pub(super) fn load(path: &Path, read: &dyn Fn(&Path) -> Result<Vec<u8>, String>) -> Result<Script, String> {
    let mut files = 0;
    let mut stack = Vec::new();
    let stmts = load_file(path, read, &mut stack, &mut files)?;
    Ok(Script { stmts, files })
}

/// How a file is known, to see a loop: its full path where it has one.
fn identity(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn load_file(path: &Path, read: &dyn Fn(&Path) -> Result<Vec<u8>, String>, stack: &mut Vec<PathBuf>, files: &mut usize) -> Result<Vec<Stmt>, String> {
    *files += 1;
    let bytes = read(path)?;
    let lines = crate::import_files::text_lines(&bytes).ok_or("not text (UTF-8 or the Windows code page)")?;
    stack.push(identity(path));
    let name = crate::import_files::file_name(path);
    let mut out = Vec::with_capacity(lines.len());
    for (i, text) in lines.into_iter().enumerate() {
        let at = format!("{name} line {}", i + 1);
        let include = match command(&text) {
            Some(("Include", target)) => Some(target.trim_start().trim_end_matches(['\r', ' ', '\t']).to_string()),
            _ => None,
        };
        let Some(target) = include.filter(|t| !t.is_empty()) else {
            out.push(Stmt::Line { at, text });
            continue;
        };
        let to = {
            let p = PathBuf::from(&target);
            if p.is_absolute() { p } else { path.parent().unwrap_or(Path::new("")).join(p) }
        };
        let body = if stack.contains(&identity(&to)) {
            Err(format!("include loop: {target} is already being read"))
        } else if stack.len() >= MAX_DEPTH {
            Err(format!("includes nest deeper than {MAX_DEPTH} files"))
        } else if *files >= MAX_FILES {
            Err(format!("more than {MAX_FILES} files included"))
        } else {
            load_file(&to, read, stack, files).map_err(|e| format!("{target} isn’t read: {e}"))
        };
        out.push(Stmt::Include { at, text, body });
    }
    stack.pop();
    Ok(out)
}

/// The sound device a translation is for (5.1).
#[derive(Clone, Copy, Debug)]
pub(super) struct Endpoint<'a> {
    /// Its friendly name, "Speakers (Realtek(R) Audio)"; empty for "any other
    /// device".
    pub name: &'a str,
    /// Its endpoint GUID with braces, from Candela's id.
    pub guid: Option<&'a str>,
    pub output: bool,
}

/// The GUID at the end of a Windows endpoint id (`{0.0.0.00000000}.{guid}`).
pub(super) fn guid_of(id: &str) -> Option<&str> {
    let g = id.rsplit_once('.').map(|(_, g)| g)?;
    (g.starts_with('{') && g.ends_with('}') && g.len() == 38).then_some(g)
}

/// How what applied to an endpoint picked it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum How {
    /// Nothing applied.
    #[default]
    Nothing,
    /// Lines for every device (before any `Device:`, or `Device: all`).
    All,
    /// A `Device:` line naming it.
    Name,
    /// A `Device:` line with its GUID.
    Guid,
}

/// Whether `patterns` (a `Device:` line's parameters) match `ep`, and how.
fn device_matches(patterns: &str, ep: &Endpoint) -> Option<How> {
    let whole = format!("{} {}", ep.name, ep.guid.unwrap_or_default()).to_lowercase();
    let name = ep.name.to_lowercase();
    let mut best = None;
    for p in patterns.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        if p.eq_ignore_ascii_case("all") {
            best = best.max(Some(How::All));
            continue;
        }
        let words: Vec<String> = p.split_whitespace().map(str::to_lowercase).collect();
        let found = words.iter().all(|w| if w.contains('{') { ep.guid.is_some() && whole.contains(w.as_str()) } else { !name.is_empty() && name.contains(w.as_str()) });
        if found {
            best = best.max(Some(if words.iter().any(|w| w.contains('{')) { How::Guid } else { How::Name }));
        }
    }
    best
}

/// A `Channel:` line's channels; `None` for all.
fn channels(params: &str) -> Option<Vec<String>> {
    const BY_NUMBER: [&str; 8] = ["L", "R", "C", "LFE", "RL", "RR", "SL", "SR"];
    let mut out = Vec::new();
    for t in params.split_whitespace() {
        if t.eq_ignore_ascii_case("all") {
            return None;
        }
        let name = match t.parse::<usize>() {
            Ok(n) if (1..=BY_NUMBER.len()).contains(&n) => BY_NUMBER[n - 1].to_string(),
            Ok(n) => format!("channel {n}"),
            Err(_) => t.to_ascii_uppercase(),
        };
        if !out.contains(&name) {
            out.push(name);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Channel names in words: "the left channel", "the channels L, C".
fn channel_words(ch: &[String]) -> String {
    match ch {
        [one] if one == "L" => "the left channel".into(),
        [one] if one == "R" => "the right channel".into(),
        [one] => format!("channel {one}"),
        many => format!("the channels {}", many.join(", ")),
    }
}

/// The processing stages lines run in (4.1 `Stage`).
#[derive(Clone, Copy, Debug)]
struct Stages {
    pre: bool,
    post: bool,
    capture: bool,
    /// Set by a `Stage:` line.
    named: bool,
}

impl Default for Stages {
    /// Without a `Stage:` line lines run on outputs (after the mix) and on
    /// microphones alike (5.1).
    fn default() -> Self {
        Stages { pre: false, post: true, capture: true, named: false }
    }
}

/// What a line does on the endpoint.
#[derive(Debug)]
enum Op {
    Filter(filters::Filter),
    Preamp(f64),
    LeftOut(String),
}

#[derive(Debug)]
struct Found {
    op: Op,
    channels: Option<Vec<String>>,
    text: String,
    at: String,
}

/// The state while lines are read.
#[derive(Clone, Debug)]
struct State {
    device: bool,
    how: How,
    channels: Option<Vec<String>>,
    stages: Stages,
    /// Inside an `If` block, how deep.
    skipping: usize,
}

/// What [`run`] makes for one endpoint.
#[derive(Debug)]
pub(super) struct Run {
    pub chain: Chain,
    /// The strongest way a line that applied chose the endpoint.
    pub how: How,
    /// A line that applied ran in a stage a `Stage:` line named.
    pub staged: bool,
    /// Bandwidths turned into Q.
    pub bandwidths: bool,
}

/// What of `script` applies to `ep`, translated at sample rate `fs`.
pub(super) fn run(script: &Script, ep: &Endpoint, fs: f64) -> Run {
    let mut found = Vec::new();
    let mut st = State { device: true, how: How::All, channels: None, stages: Stages::default(), skipping: 0 };
    let mut out = Run { chain: Chain::new(ep.output), how: How::Nothing, staged: false, bandwidths: false };
    walk(&script.stmts, ep, &mut st, &mut found, &mut out);
    resolve(found, fs, &mut out);
    out
}

fn walk(stmts: &[Stmt], ep: &Endpoint, st: &mut State, found: &mut Vec<Found>, out: &mut Run) {
    for s in stmts {
        let (at, text) = match s {
            Stmt::Line { at, text } | Stmt::Include { at, text, .. } => (at, text),
        };
        let Some((cmd, params)) = command(text) else { continue };
        let line = text.trim().to_string();
        // An If block: every branch skipped, nested ones too.
        if st.skipping > 0 {
            match cmd {
                "If" => st.skipping += 1,
                "EndIf" => st.skipping -= 1,
                _ => {}
            }
            continue;
        }
        if cmd == "Device" {
            match device_matches(params, ep) {
                Some(how) => {
                    st.device = true;
                    st.how = how;
                }
                None => st.device = false,
            }
            continue;
        }
        if !st.device {
            if cmd == "If" {
                st.skipping = 1;
            }
            continue;
        }
        let push = |op: Op, st: &State, found: &mut Vec<Found>, out: &mut Run| add(op, st, ep, found, out, &line, at);
        if text.contains('`') && !matches!(cmd, "If" | "ElseIf" | "Else" | "EndIf" | "Eval") {
            push(Op::LeftOut("an inline expression: Candela doesn’t evaluate Equalizer APO’s expressions".into()), st, found, out);
            continue;
        }
        match cmd {
            "Channel" => st.channels = channels(params),
            "Stage" => {
                let words: Vec<String> = params.split([' ', '\t', ',']).filter(|w| !w.is_empty()).map(str::to_ascii_lowercase).collect();
                st.stages = Stages { pre: words.iter().any(|w| w == "pre-mix"), post: words.iter().any(|w| w == "post-mix"), capture: words.iter().any(|w| w == "capture"), named: true };
            }
            "Preamp" => {
                let first = params.split_whitespace().next().unwrap_or_default();
                let num = first.trim_end_matches(|c: char| c.is_ascii_alphabetic());
                match filters::number(num, false).filter(|v| v.is_finite()) {
                    Some(v) => push(Op::Preamp(v), st, found, out),
                    None => push(Op::LeftOut("its gain isn’t a number".into()), st, found, out),
                }
            }
            "Include" => {
                if let Stmt::Include { body, .. } = s {
                    match body {
                        Ok(inner) => {
                            let saved = st.clone();
                            st.skipping = 0;
                            walk(inner, ep, st, found, out);
                            // The channel selection and the device state end
                            // with the included file (4.1). The stage goes on:
                            // whether it should is open (14.17).
                            st.channels = saved.channels;
                            st.device = saved.device;
                            st.how = saved.how;
                            st.skipping = saved.skipping;
                        }
                        Err(why) => {
                            out.how = out.how.max(st.how);
                            found.push(Found { op: Op::LeftOut(why.clone()), channels: None, text: line.clone(), at: at.clone() });
                        }
                    }
                }
            }
            "GraphicEQ" => push(Op::LeftOut("a graphic equaliser: Candela’s equaliser has at most 10 parametric bands, and fitting them to the curve isn’t done yet".into()), st, found, out),
            "Copy" => push(Op::LeftOut("copies or mixes channels: Candela has nothing like it".into()), st, found, out),
            "Delay" => push(Op::LeftOut("a delay: Candela has none".into()), st, found, out),
            "Convolution" => push(Op::LeftOut("a convolution with an impulse response: Candela has none".into()), st, found, out),
            "VSTPlugin" => push(Op::LeftOut("a VST plug-in: Candela doesn’t run other plug-ins".into()), st, found, out),
            "Eval" => push(Op::LeftOut("an expression: Candela doesn’t evaluate Equalizer APO’s expressions".into()), st, found, out),
            "If" => {
                push(Op::LeftOut("an If block: Candela doesn’t evaluate Equalizer APO’s expressions, so no line up to its EndIf is translated".into()), st, found, out);
                st.skipping = 1;
            }
            "ElseIf" | "Else" | "EndIf" => {}
            c if c.starts_with("Filter") => match filters::filter_line(params) {
                Read::Off => {}
                Read::Filter(f) => push(Op::Filter(f), st, found, out),
                Read::Ignored(why) => push(Op::LeftOut(format!("Equalizer APO ignores this line too: {why}")), st, found, out),
            },
            _ => push(Op::LeftOut("a command Candela doesn’t know".into()), st, found, out),
        }
    }
}

/// Line `line` doing `op`, when it runs on `ep` in the stage `st` is in.
fn add(op: Op, st: &State, ep: &Endpoint, found: &mut Vec<Found>, out: &mut Run, line: &str, at: &str) {
    let mut keep = |op: Op, channels: Option<Vec<String>>| {
        out.how = out.how.max(st.how);
        found.push(Found { op, channels, text: line.to_string(), at: at.to_string() });
    };
    if ep.output {
        if st.stages.post {
            out.staged |= st.stages.named;
            keep(op, st.channels.clone());
        } else if st.stages.pre {
            keep(Op::LeftOut("runs in Equalizer APO’s pre-mix stage, on each program’s sound before the mix; Candela’s effects run after it".into()), None);
        }
    } else if st.stages.capture {
        out.staged |= st.stages.named;
        keep(op, st.channels.clone());
    }
}

/// The lines that applied, by channel (6.1), into the chain.
fn resolve(found: Vec<Found>, fs: f64, out: &mut Run) {
    // A line on the left channel only and its twin on the right only are
    // translated once; a line on both is as one for every channel of a
    // stereo device.
    let only = |f: &Found, c: &str| f.channels.as_deref().is_some_and(|ch| ch.len() == 1 && ch[0] == c);
    let mut twin: Vec<Option<usize>> = vec![None; found.len()];
    for i in 0..found.len() {
        if matches!(found[i].op, Op::LeftOut(_)) || !only(&found[i], "L") {
            continue;
        }
        let j = (0..found.len()).find(|&j| twin[j].is_none() && only(&found[j], "R") && op_text(&found[j]) == op_text(&found[i]));
        if let Some(j) = j {
            twin[i] = Some(j);
            twin[j] = Some(i);
        }
    }
    if twin.iter().any(Option::is_some) {
        out.chain.notes.push("The left and the right channel carry the same filter: Candela translates it once, for both.".into());
    }
    let stereo = |ch: &[String]| ch.len() == 2 && ch.iter().any(|c| c == "L") && ch.iter().any(|c| c == "R");
    for (i, f) in found.into_iter().enumerate() {
        let Found { op, channels, text, at } = f;
        let at = Some(at);
        if let Op::LeftOut(why) = op {
            out.chain.left_out(text, at, why);
            continue;
        }
        if let Some(ch) = &channels {
            match twin[i] {
                // Its twin on the left channel is translated.
                Some(_) if ch[0] == "R" => continue,
                Some(_) => {}
                None if stereo(ch) => {}
                None => {
                    out.chain.left_out(text, at, format!("only on {}: Candela’s effects treat every channel alike", channel_words(ch)));
                    continue;
                }
            }
        }
        match op {
            Op::Preamp(v) => out.chain.gain(text, at, v),
            Op::Filter(f) => match filters::band(&f, fs) {
                Made::Band(b, approx) => {
                    out.bandwidths |= f.bw.is_some() && f.q.is_none();
                    out.chain.band(text, at, b, approx);
                }
                Made::LeftOut(why) => out.chain.left_out(text, at, why),
                Made::Ignored(why) => out.chain.left_out(text, at, format!("Equalizer APO ignores this line too: {why}")),
            },
            Op::LeftOut(_) => unreachable!("handled above"),
        }
    }
    if out.bandwidths {
        out.chain.notes.push(format!("Bandwidths are turned into Q at {} kHz, the usual rate: at another rate the Q would differ very slightly.", fs / 1000.0));
    }
}

/// What a line does, to compare two channels' lines.
fn op_text(f: &Found) -> String {
    match &f.op {
        Op::Filter(x) => format!("{x:?}"),
        Op::Preamp(v) => format!("preamp {v}"),
        Op::LeftOut(w) => w.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_micfx::eq::BandKind;
    use std::collections::BTreeMap;

    /// Files in memory, by name.
    fn files(list: &[(&str, &str)]) -> impl Fn(&Path) -> Result<Vec<u8>, String> + use<> {
        let map: BTreeMap<PathBuf, Vec<u8>> = list.iter().map(|(n, t)| (PathBuf::from("/eapo").join(n), t.as_bytes().to_vec())).collect();
        move |p: &Path| map.get(p).cloned().ok_or_else(|| format!("{} not found", p.display()))
    }

    /// One filter line as 13 writes them.
    fn filter(n: usize, kind: &str, fc: &str, gain: &str, q: &str) -> String {
        format!("Filter {n}: ON {kind} Fc {fc} Hz Gain {gain} dB Q {q}")
    }

    /// Golden G1: an AutoEq file, every band exact.
    #[test]
    fn an_autoeq_file_becomes_ten_bands_and_the_gain() {
        let rows = [
            ("LSC", "95", "5.8", "0.70"),
            ("PK", "7900", "4.6", "1.60"),
            ("PK", "140", "-2.7", "0.60"),
            ("PK", "42", "1.1", "2.80"),
            ("PK", "2900", "-2.2", "3.10"),
            ("HSC", "11000", "-1.8", "0.70"),
            ("PK", "1350", "-0.9", "2.20"),
            ("PK", "2250", "1.5", "2.90"),
            ("PK", "640", "0.6", "1.30"),
            ("PK", "5100", "-1.4", "4.80"),
        ];
        let mut text = String::from("Preamp: -5.4 dB\r\n");
        for (i, (k, fc, g, q)) in rows.iter().enumerate() {
            text.push_str(&filter(i + 1, k, fc, g, q));
            text.push_str("\r\n");
        }
        let read = files(&[("x ParametricEQ.txt", &text)]);
        let s = load(Path::new("/eapo/x ParametricEQ.txt"), &read).unwrap();
        let r = run(&s, &Endpoint { name: "", guid: None, output: true }, 48000.0);
        let c = &r.chain;
        assert!(c.lines.iter().all(|l| l.quality == super::super::model::Quality::Exact), "{:#?}", c.lines);
        let got: Vec<(BandKind, f32, f32, f32)> = c.bands.iter().map(|b| (b.kind, b.hz, b.gain_db, b.q)).collect();
        let want: Vec<(BandKind, f32, f32, f32)> = rows
            .iter()
            .map(|(k, fc, g, q)| {
                let kind = match *k {
                    "LSC" => BandKind::LowShelf,
                    "HSC" => BandKind::HighShelf,
                    _ => BandKind::Peak,
                };
                (kind, fc.parse().unwrap(), g.parse().unwrap(), q.parse().unwrap())
            })
            .collect();
        assert_eq!(got, want);
        let patch = c.patch();
        assert_eq!(patch["pre_gain"], serde_json::json!({"on": true, "db": -5.4}));
        assert_eq!(patch["eq"]["on"], true);
        assert!(!patch.contains_key("compressor") && !patch.contains_key("limiter"), "unchanged");
        assert_eq!(r.how, How::All);
    }

    /// Golden G3: devices, channels and an include.
    #[test]
    fn devices_channels_and_includes() {
        let guid = "{3f0b8a1e-0c4d-4b8e-9d21-6a1f2c3d4e5f}";
        let config = [
            "Preamp: -3 dB".to_string(),
            "Device: Speakers Realtek".into(),
            "Include: speakers.txt".into(),
            format!("Device: {guid}"),
            "Channel: L".into(),
            "Filter: ON PK Fc 200 Hz Gain -2 dB Q 1".into(),
            "Channel: R".into(),
            "Filter: ON PK Fc 200 Hz Gain -2 dB Q 1".into(),
            "Device: all".into(),
            "Channel: L".into(),
            "Filter: ON PK Fc 60 Hz Gain 4 dB Q 1".into(),
        ]
        .join("\n");
        let read = files(&[("config.txt", &config), ("speakers.txt", "Filter: ON PK Fc 3000 Hz Gain 2 dB Q 2\n")]);
        let s = load(Path::new("/eapo/config.txt"), &read).unwrap();
        assert_eq!(s.files, 2);
        let bands = |r: &Run| r.chain.bands.iter().map(|b| (b.hz, b.gain_db, b.q)).collect::<Vec<_>>();
        let line11 = |r: &Run| r.chain.lines.iter().find(|l| l.from.as_deref() == Some("config.txt line 11")).cloned().unwrap();

        let speakers = run(&s, &Endpoint { name: "Speakers (Realtek(R) Audio)", guid: Some("{00000000-0000-0000-0000-000000000001}"), output: true }, 48000.0);
        assert_eq!(bands(&speakers), [(3000.0, 2.0, 2.0)]);
        assert_eq!(speakers.chain.gain_db, Some(-3.0));
        assert_eq!(speakers.how, How::Name);
        assert_eq!(line11(&speakers).why.as_deref(), Some("only on the left channel: Candela’s effects treat every channel alike"));

        let phones = run(&s, &Endpoint { name: "Headphones (USB Audio)", guid: Some(guid), output: true }, 48000.0);
        assert_eq!(bands(&phones), [(200.0, -2.0, 1.0)], "left and right alike: once");
        assert_eq!(phones.chain.gain_db, Some(-3.0));
        assert_eq!(phones.how, How::Guid);
        assert_eq!(line11(&phones).candela, None);

        let other = run(&s, &Endpoint { name: "", guid: None, output: true }, 48000.0);
        assert!(other.chain.bands.is_empty());
        assert_eq!(other.chain.gain_db, Some(-3.0));
        assert_eq!(line11(&other).candela, None);
        assert_eq!(other.how, How::All);
    }

    #[test]
    fn loops_ifs_stages_and_missing_files_are_reported_and_the_rest_read() {
        let config = "Include: config.txt\nInclude: gone.txt\nIf: `sampleRate == 44100`\nFilter: ON PK Fc 100 Hz Gain 3 dB Q 1\nIf: x\nEndIf:\nEndIf:\nPreamp: `a+1` dB\nStage: pre-mix\nPreamp: -1 dB\nStage: capture\nFilter: ON PK Fc 300 Hz Gain 1 dB Q 1\nStage: post-mix\nFilter: ON PK Fc 500 Hz Gain 1 dB Q 1\nGraphicEQ: 20 0; 100 3\n";
        let read = files(&[("config.txt", config)]);
        let s = load(Path::new("/eapo/config.txt"), &read).unwrap();
        let out = run(&s, &Endpoint { name: "", guid: None, output: true }, 48000.0);
        let why: Vec<&str> = out.chain.lines.iter().filter_map(|l| l.why.as_deref()).collect();
        assert!(why[0].starts_with("include loop"), "{why:?}");
        assert!(why[1].starts_with("gone.txt isn’t read"), "{why:?}");
        assert!(why.iter().any(|w| w.starts_with("an inline expression")), "{why:?}");
        assert!(why.iter().any(|w| w.starts_with("an If block")), "{why:?}");
        assert!(why.iter().any(|w| w.contains("pre-mix")), "{why:?}");
        assert!(why.iter().any(|w| w.starts_with("a graphic equaliser")), "{why:?}");
        assert_eq!(out.chain.bands.iter().map(|b| b.hz).collect::<Vec<_>>(), [500.0], "nothing from the If block, the capture stage only on microphones");
        let mic = run(&s, &Endpoint { name: "", guid: None, output: false }, 48000.0);
        assert_eq!(mic.chain.bands.iter().map(|b| b.hz).collect::<Vec<_>>(), [300.0], "post-mix runs on playback only");
        assert!(mic.staged);
        assert_eq!(mic.chain.gain_db, None, "pre-mix runs on playback only");
    }

    #[test]
    fn guids_come_from_candelas_ids() {
        assert_eq!(guid_of("{0.0.0.00000000}.{3f0b8a1e-0c4d-4b8e-9d21-6a1f2c3d4e5f}"), Some("{3f0b8a1e-0c4d-4b8e-9d21-6a1f2c3d4e5f}"));
        assert_eq!(guid_of("demo:speakers"), None);
    }
}
