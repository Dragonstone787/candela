//! The rules for changing a GPU's values, apart from any driver so they can be
//! tested with a fake backend:
//!
//! - every value is checked against the card's own minimum and maximum, read
//!   fresh, before anything is written; one bad value and nothing is written;
//! - a value the card already has is not written again;
//! - after writing, the GPU is read again and the result says what it took;
//! - "Reset" writes the driver defaults (the default power limit, offsets 0), and
//!   only for the values that differ from them;
//! - "Apply at start" writes saved values that still fit the card and differ from
//!   what it has, and skips the rest with a note;
//! - NVIDIA's core clock limit: a number is always a limit at that clock, "no
//!   limit" is the explicit [`crate::NO_LIMIT`] (JSON `null`), planned and
//!   handed to the backend as such, and "Reset" writes it. A limit is written
//!   before the core offset of the same change, no limit after it
//!   (docs/protocols/gpu-undervolt-interfaces.md 7.1);
//! - a change of several values is one unit: a value that makes another one
//!   safe goes first (the clock limit before a raised offset, a lowered clock
//!   before a lowered voltage), the first write the driver refuses stops the
//!   change, and what was written before it is put back ([`execute`]). At
//!   start, a value that can't be applied takes the one that needs it along
//!   ([`plan_start`]): a raised NVIDIA offset is never written without the
//!   limit saved with it.

use crate::backend::{GpuBackend, WriteError};
use crate::model::{
    Context, Control, ControlView, GpuReading, GpuView, NO_LIMIT, Range, Setting, Unit, Values,
    field, is_no_limit, same,
};
use serde::Serialize;
use std::collections::BTreeMap;

/// Settings a driver refused this session (unsupported, no permission), by GPU id:
/// greyed out with the driver's answer until the service restarts.
pub type Blocked = BTreeMap<(String, Setting), String>;

/// Why a setting can't be changed now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// The card or driver doesn't offer it.
    Unsupported(String),
    /// The card allows one value only (laptops often fix their power limit).
    Fixed(String),
    /// The driver refused an earlier change this session.
    Blocked(String),
    /// The backend is experimental and experimental drivers are off.
    Experimental(String),
    /// Needs admin mode (root on Linux).
    NeedsAdmin(String),
}

impl Unavailable {
    pub fn reason(&self) -> &str {
        match self {
            Unavailable::Unsupported(r)
            | Unavailable::Fixed(r)
            | Unavailable::Blocked(r)
            | Unavailable::Experimental(r)
            | Unavailable::NeedsAdmin(r) => r,
        }
    }
}

/// The text shown when a change needs administrator rights.
pub fn needs_admin_text() -> &'static str {
    if cfg!(windows) {
        "Needs admin mode: Candela has to run with administrator rights to change it"
    } else {
        "Needs root: on Linux only root can change it, and Candela runs as your account"
    }
}

/// Whether `setting` of `gpu` can be changed now, and its range if so.
pub fn availability<'a>(
    gpu: &'a GpuReading,
    setting: Setting,
    ctx: Context,
    blocked: &Blocked,
) -> Result<&'a Range, Unavailable> {
    let range = match gpu.control(setting) {
        Some(Control::Supported { range, .. }) => range,
        Some(Control::Unsupported { reason, .. }) => {
            return Err(Unavailable::Unsupported(reason.clone()));
        }
        None => {
            return Err(Unavailable::Unsupported(format!(
                "This card's driver has no {} setting",
                setting.label()
            )));
        }
    };
    if range.max <= range.min {
        let unit = gpu.unit(setting);
        return Err(Unavailable::Fixed(format!(
            "This card's {} is fixed at {}",
            setting.label(),
            amount(range.current, unit)
        )));
    }
    if let Some(reason) = blocked.get(&(gpu.id.clone(), setting)) {
        return Err(Unavailable::Blocked(format!(
            "The driver refused the last change: {reason}"
        )));
    }
    gpu_access(gpu, ctx)?;
    Ok(range)
}

/// Whether Candela may change anything on this GPU now: experimental backends
/// need experimental drivers on, and most drivers want administrator rights.
pub fn gpu_access(gpu: &GpuReading, ctx: Context) -> Result<(), Unavailable> {
    if gpu.experimental && !ctx.experimental {
        return Err(Unavailable::Experimental(format!(
            "{} tuning is experimental (written from the vendor's documentation, not yet tried on a real card): turn on experimental drivers on the Modules page to change it",
            vendor_name(gpu)
        )));
    }
    if gpu.writes_need_admin && ctx.elevated == Some(false) {
        return Err(Unavailable::NeedsAdmin(needs_admin_text().to_string()));
    }
    Ok(())
}

fn vendor_name(gpu: &GpuReading) -> &'static str {
    match gpu.vendor {
        crate::model::Vendor::Nvidia => "NVIDIA",
        crate::model::Vendor::Amd => "AMD",
    }
}

/// `575 W`, `-100 MHz`, `15 %`, `on`.
pub(crate) fn amount(v: f64, unit: Unit) -> String {
    if unit == Unit::Toggle {
        return if v >= 0.5 { "on" } else { "off" }.to_string();
    }
    let n = if v.fract().abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    };
    format!("{n} {}", unit.symbol())
}

/// What the website gets for one GPU. `saved` is what Candela last set on it.
pub fn view(gpu: &GpuReading, ctx: Context, blocked: &Blocked, saved: Option<&Values>) -> GpuView {
    let control = |setting| control_view(gpu, setting, ctx, blocked, saved);
    GpuView {
        id: gpu.id.clone(),
        vendor: gpu.vendor,
        backend: gpu.backend,
        name: gpu.name.clone(),
        driver_version: gpu.driver_version.clone(),
        experimental: gpu.experimental,
        live: gpu.live.clone(),
        power_limit: control(Setting::PowerLimit),
        core_offset: control(Setting::CoreOffset),
        mem_offset: control(Setting::MemOffset),
        extra: gpu
            .extra
            .iter()
            .map(|(s, _)| (s.key(), control(*s)))
            .collect(),
        factory_reset: gpu.factory_reset,
        notes: gpu.notes.clone(),
        pci: gpu.pci,
        card_modes: crate::card_modes::for_reading(gpu),
        memory: crate::memory::layout(&crate::memory::MemoryFacts {
            pci_id: gpu.memory.pci_id.or(gpu.pci.map(|p| (p.vendor, p.device_id))),
            ..gpu.memory.clone()
        }),
    }
}

fn control_view(
    gpu: &GpuReading,
    setting: Setting,
    ctx: Context,
    blocked: &Blocked,
    saved: Option<&Values>,
) -> ControlView {
    let unit = gpu.unit(setting);
    let field = field(setting, unit);
    let range = gpu.control(setting).and_then(Control::range);
    let access = availability(gpu, setting, ctx, blocked);
    let takes_no_limit = range.is_some() && gpu.takes_no_limit(setting);
    let no_limit = takes_no_limit && range.is_some_and(|r| is_no_limit(r.current));
    let saved = saved.and_then(|s| s.get(field));
    let saved_no_limit = saved.is_some_and(is_no_limit);
    ControlView {
        field,
        supported: range.is_some(),
        unit,
        // No limit shows at the top of the range, with `no_limit` saying so.
        current: range.map(|r| if no_limit { r.max } else { r.current }),
        default: range.and_then(|r| r.default),
        min: range.map(|r| r.min),
        max: range.map(|r| r.max),
        step: range.map(|r| r.step),
        changed: !no_limit && range.is_some_and(|r| r.default.is_some_and(|d| !same(d, r.current))),
        unreported: range.is_some_and(|r| r.unreported),
        takes_no_limit,
        no_limit,
        saved: saved.filter(|v| !is_no_limit(*v)),
        saved_no_limit,
        writable: access.is_ok(),
        needs_admin: matches!(access, Err(Unavailable::NeedsAdmin(_))),
        reason: access.err().map(|u| u.reason().to_string()),
    }
}

/// Why a change was refused before anything was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A malformed request: no values, a value in the wrong unit, outside the
    /// card's limits, or not a whole number where the driver needs one.
    Invalid(String),
    /// Needs admin mode.
    NeedsAdmin(String),
    /// Unsupported, fixed, refused before, or experimental.
    Unavailable(String),
}

impl Refusal {
    pub fn message(&self) -> &str {
        match self {
            Refusal::Invalid(m) | Refusal::NeedsAdmin(m) | Refusal::Unavailable(m) => m,
        }
    }
}

impl From<Unavailable> for Refusal {
    fn from(u: Unavailable) -> Self {
        match u {
            Unavailable::NeedsAdmin(m) => Refusal::NeedsAdmin(m),
            other => Refusal::Unavailable(other.reason().to_string()),
        }
    }
}

/// One value to write.
#[derive(Clone, Debug, PartialEq)]
pub struct Write {
    pub setting: Setting,
    /// The API field, for results and saving.
    pub field: &'static str,
    /// What the card had when the change was planned.
    pub from: f64,
    pub to: f64,
    /// Written even when `from` is `to`: the driver can't report the value, so
    /// `from` is only what Candela last set.
    pub force: bool,
}

/// Writes to make, and the values left alone with the reason.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub writes: Vec<Write>,
    pub skipped: Vec<String>,
}

/// The value asked for `setting`, refusing the field of the other power unit.
fn requested(
    gpu: &GpuReading,
    setting: Setting,
    values: &Values,
) -> Result<Option<(&'static str, f64)>, Refusal> {
    let unit = gpu.unit(setting);
    let field = field(setting, unit);
    if setting == Setting::PowerLimit {
        let (other, other_value) = match unit {
            Unit::Percent => ("power_limit_w", values.power_limit_w),
            _ => ("power_limit_pct", values.power_limit_pct),
        };
        if other_value.is_some() {
            let how = if unit == Unit::Percent {
                "in percent"
            } else {
                "in watts"
            };
            return Err(Refusal::Invalid(format!(
                "{} states its power limit {how}: send {field}, not {other}",
                gpu.name
            )));
        }
    }
    Ok(values.get(field).map(|v| (field, v)))
}

/// Checks a value against the card's own limits.
fn check(gpu: &GpuReading, setting: Setting, range: &Range, value: f64) -> Result<(), String> {
    let unit = gpu.unit(setting);
    let what = setting.label();
    if is_no_limit(value) && gpu.takes_no_limit(setting) {
        return Ok(());
    }
    if !value.is_finite() {
        return Err(format!("the {what} must be a number"));
    }
    if unit.whole() && (value - value.round()).abs() > 1e-9 {
        return Err(format!(
            "the {what} must be a whole number of {}",
            unit.symbol()
        ));
    }
    const EPS: f64 = 1e-9;
    if value < range.min - EPS {
        return Err(format!(
            "{} {what} {} is below this card's minimum of {}",
            gpu.name,
            amount(value, unit),
            amount(range.min, unit)
        ));
    }
    if value > range.max + EPS {
        return Err(format!(
            "{} {what} {} is above this card's maximum of {}",
            gpu.name,
            amount(value, unit),
            amount(range.max, unit)
        ));
    }
    if unit.whole() && range.step > 1.0 {
        let steps = (value - range.min) / range.step;
        if (steps - steps.round()).abs() > 1e-9 {
            return Err(format!(
                "the {what} goes in steps of {} from {}",
                amount(range.step, unit),
                amount(range.min, unit)
            ));
        }
    }
    Ok(())
}

/// Plans a change the user asked for. Every value is checked first; any problem
/// refuses the whole change, so nothing is half applied.
pub fn plan_change(
    gpu: &GpuReading,
    values: &Values,
    ctx: Context,
    blocked: &Blocked,
) -> Result<Plan, Refusal> {
    if values.is_empty() {
        return Err(Refusal::Invalid(format!(
            "nothing to change: send {}",
            Values::FIELDS.join(", ")
        )));
    }
    let mut writes = Vec::new();
    for setting in Setting::ALL {
        let Some((field, value)) = requested(gpu, setting, values)? else {
            continue;
        };
        let range = availability(gpu, setting, ctx, blocked)?;
        check(gpu, setting, range, value).map_err(Refusal::Invalid)?;
        writes.push(Write {
            setting,
            field,
            from: range.current,
            to: value,
            force: range.unreported,
        });
    }
    safer_first(&mut writes);
    Ok(Plan {
        writes,
        skipped: Vec::new(),
    })
}

/// Whether write `w` lowers a core clock: a lower offset or a lower highest
/// clock (a number; no limit lowers nothing).
fn lowers_clock(w: &Write) -> bool {
    matches!(w.setting, Setting::CoreOffset | Setting::CoreClockMax)
        && !is_no_limit(w.to)
        && w.to < w.from
        && !same(w.to, w.from)
}

/// Whether write `w` lowers the core voltage (an undervolt, or less of an
/// overvolt).
fn lowers_voltage(w: &Write) -> bool {
    w.setting == Setting::Voltage && w.to < w.from && !same(w.to, w.from)
}

/// The order of a change's writes: what makes the card safer before what needs
/// it. The clock limit before the offset ([`limit_first`]), and a lowered
/// clock before a lowered voltage (AMD: the lower voltage is found for the
/// lower clock, and would run the full clock for the moment between the two
/// writes otherwise). The way back is the reverse by [`Setting::ALL`]'s order
/// already: the voltage up before the clocks, the offset down before no limit.
fn safer_first(writes: &mut Vec<Write>) {
    limit_first(writes);
    let Some(volt) = writes.iter().position(lowers_voltage) else {
        return;
    };
    if let Some(clock) = writes.iter().rposition(lowers_clock)
        && volt < clock
    {
        let w = writes.remove(volt);
        writes.insert(clock, w);
    }
}

/// A clock limit that is being set (any number, the top of the span too) goes
/// before the core clock offset: on NVIDIA a positive offset without its limit
/// in place is an overclock for the moment between the two writes
/// (docs/protocols/gpu-undervolt-interfaces.md 7.1). No limit
/// ([`crate::NO_LIMIT`]) stays after the offset, so the offset goes back first
/// (7.1 step 5).
fn limit_first(writes: &mut Vec<Write>) {
    let Some(limit) = writes.iter().position(|w| w.setting == Setting::CoreClockMax) else {
        return;
    };
    let Some(offset) = writes.iter().position(|w| w.setting == Setting::CoreOffset) else {
        return;
    };
    if offset < limit && !is_no_limit(writes[limit].to) {
        let w = writes.remove(limit);
        writes.insert(offset, w);
    }
}

/// Plans "Reset": the driver default of every value that differs from it
/// (NVIDIA's clock limit: no limit, [`crate::NO_LIMIT`], always written as the
/// driver can't report it). Values that can't be changed at all are left as
/// they are, with a note; needing admin mode, or experimental drivers, refuses
/// the reset. A value without a default (where the backend recorded none) is
/// left as it is. NVIDIA's clock limit stays too while a raised core offset
/// can't be reset: without the limit that offset is an overclock.
pub fn plan_reset(gpu: &GpuReading, ctx: Context, blocked: &Blocked) -> Result<Plan, Refusal> {
    let mut plan = Plan::default();
    // A raised core offset stays on the card (it can't be changed).
    let mut offset_stays = false;
    for setting in Setting::ALL {
        let Some(Control::Supported { range, .. }) = gpu.control(setting) else {
            continue;
        };
        let default = if gpu.takes_no_limit(setting) { Some(NO_LIMIT) } else { range.default };
        let Some(default) = default else {
            continue;
        };
        if same(range.current, default) && !range.unreported {
            continue;
        }
        match availability(gpu, setting, ctx, blocked) {
            Ok(_) => plan.writes.push(Write {
                setting,
                field: gpu.field(setting),
                from: range.current,
                to: default,
                force: range.unreported,
            }),
            Err(u @ (Unavailable::NeedsAdmin(_) | Unavailable::Experimental(_))) => {
                return Err(u.into());
            }
            Err(u) => {
                offset_stays |= setting == Setting::CoreOffset && range.current > default;
                plan.skipped
                    .push(format!("{}: {}", setting.label(), u.reason()));
            }
        }
    }
    if offset_stays
        && let Some(i) = plan
            .writes
            .iter()
            .position(|w| w.setting == Setting::CoreClockMax && is_no_limit(w.to))
    {
        plan.writes.remove(i);
        plan.skipped.push(format!(
            "{}: left in place while the {} can't be reset",
            Setting::CoreClockMax.label(),
            Setting::CoreOffset.label()
        ));
    }
    safer_first(&mut plan.writes);
    Ok(plan)
}

/// Plans "Apply at start" from the values the user saved for this GPU: those that
/// still fit the card and differ from what it has. Anything else is skipped with
/// a note, never forced. A value that can't be applied takes along the one it
/// makes safe: without the saved clock limit (NVIDIA) no raised core offset is
/// written, which alone is an overclock; without the saved lower clock (AMD) no
/// lowered voltage is, which was found for that clock.
pub fn plan_start(gpu: &GpuReading, saved: &Values, ctx: Context, blocked: &Blocked) -> Plan {
    let mut plan = Plan::default();
    // The values that couldn't be planned, with what was saved for each.
    let mut left_out: Vec<(Setting, f64)> = Vec::new();
    for setting in Setting::ALL {
        let value = match requested(gpu, setting, saved) {
            Ok(Some((_, v))) => v,
            Ok(None) => continue,
            Err(r) => {
                plan.skipped.push(r.message().to_string());
                continue;
            }
        };
        let range = match availability(gpu, setting, ctx, blocked) {
            Ok(r) => r,
            Err(u) => {
                plan.skipped
                    .push(format!("{}: {}", setting.label(), u.reason()));
                left_out.push((setting, value));
                continue;
            }
        };
        if let Err(e) = check(gpu, setting, range, value) {
            plan.skipped.push(e);
            left_out.push((setting, value));
            continue;
        }
        if same(range.current, value) && !range.unreported {
            continue;
        }
        plan.writes.push(Write {
            setting,
            field: gpu.field(setting),
            from: range.current,
            to: value,
            force: range.unreported,
        });
    }
    drop_dependents(gpu, &mut plan, &left_out);
    safer_first(&mut plan.writes);
    plan
}

/// Takes out of `plan` the writes that need a value among `left_out` (saved,
/// but it can't be applied now), with a note for each.
fn drop_dependents(gpu: &GpuReading, plan: &mut Plan, left_out: &[(Setting, f64)]) {
    // NVIDIA: the saved limit is what makes the raised offset an undervolt.
    let limit_out = left_out
        .iter()
        .any(|(s, v)| *s == Setting::CoreClockMax && gpu.takes_no_limit(*s) && !is_no_limit(*v));
    if limit_out
        && let Some(i) = plan.writes.iter().position(|w| {
            w.setting == Setting::CoreOffset && w.to > 0.0 && w.to > w.from && !same(w.to, w.from)
        })
    {
        plan.writes.remove(i);
        plan.skipped.push(format!(
            "{}: not applied without the {} saved with it (alone it would overclock the card)",
            Setting::CoreOffset.label(),
            Setting::CoreClockMax.label()
        ));
    }
    // AMD: the saved lower clock is what the lowered voltage was found for. A
    // clock whose value now can't be read counts as lowered.
    let clock_out = gpu.vendor == crate::model::Vendor::Amd
        && left_out.iter().any(|(s, v)| {
            matches!(s, Setting::CoreOffset | Setting::CoreClockMax)
                && gpu
                    .control(*s)
                    .and_then(Control::range)
                    .is_none_or(|r| *v < r.current && !same(*v, r.current))
        });
    if clock_out && let Some(i) = plan.writes.iter().position(lowers_voltage) {
        plan.writes.remove(i);
        plan.skipped.push(format!(
            "{}: not applied without the lower core clock saved with it",
            Setting::Voltage.label()
        ));
    }
}

/// What happened to one value.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WriteResult {
    pub setting: Setting,
    pub field: &'static str,
    pub requested: f64,
    /// What the card reports afterwards: it may round the value, or keep the old
    /// one if the driver ignored it.
    pub applied: Option<f64>,
    /// A write was sent (false: the card had the value already).
    pub written: bool,
    /// The driver accepted it.
    pub ok: bool,
    pub error: Option<String>,
    /// The value was written, and a later write of the same change failed:
    /// `true`, it was put back to what the card had before; `false`, it
    /// couldn't be put back and is still on the card. Either way `ok` is
    /// false: the change didn't take.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undone: Option<bool>,
    #[serde(skip)]
    pub failure: Option<WriteError>,
}

/// The results of a change, with the GPU as read afterwards.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub results: Vec<WriteResult>,
    pub after: Option<GpuReading>,
}

impl Outcome {
    pub fn ok(&self) -> bool {
        self.results.iter().all(|r| r.ok)
    }
}


/// Writes a plan as one unit, then reads the GPU again to report what it
/// actually took. The first write the driver refuses stops the change: the
/// writes after it aren't sent, and the values written before it are put back
/// to what the card had, last one first (best effort; [`WriteResult::undone`]
/// says how each went). So no part of a change stays on the card without the
/// rest: no raised offset without its limit, no lowered voltage without its
/// lowered clock.
pub fn execute(backend: &mut dyn GpuBackend, id: &str, writes: &[Write]) -> Outcome {
    run(backend, id, writes, true)
}

/// Writes a "Reset" plan ([`plan_reset`]): every value goes toward the
/// driver's default, so nothing is put back when a write fails and the other
/// values still go. Only a write that needs the failed one is left out: the
/// clock limit stays while the core offset didn't go back (with the offset
/// still raised it is what keeps the card from an overclock), and no clock is
/// raised while the voltage didn't go back up.
pub fn execute_reset(backend: &mut dyn GpuBackend, id: &str, writes: &[Write]) -> Outcome {
    run(backend, id, writes, false)
}

/// Why write `w` of a reset isn't sent after the writes in `failed` didn't
/// take, if it needs one of them.
fn reset_needs(w: &Write, failed: &[&Write]) -> Option<&'static str> {
    let raised = |w: &Write| w.to > w.from && !same(w.to, w.from);
    let failed_one = |s: Setting| failed.iter().find(|f| f.setting == s);
    if w.setting == Setting::CoreClockMax
        && is_no_limit(w.to)
        && failed_one(Setting::CoreOffset).is_some_and(|f| f.from > f.to)
    {
        return Some("left in place: the core clock offset didn't go back");
    }
    if matches!(w.setting, Setting::CoreOffset | Setting::CoreClockMax | Setting::CoreClockMin)
        && !is_no_limit(w.to)
        && raised(w)
        && failed_one(Setting::Voltage).is_some_and(|f| raised(f))
    {
        return Some("left as it is: the core voltage didn't go back up");
    }
    None
}

fn run(backend: &mut dyn GpuBackend, id: &str, writes: &[Write], unit: bool) -> Outcome {
    let mut results: Vec<WriteResult> = Vec::with_capacity(writes.len());
    // The writes that failed (a unit stops at the first).
    let mut failed: Vec<&Write> = Vec::new();
    for w in writes {
        let (written, failure, error) = if unit && let Some(first) = failed.first() {
            (false, None, Some(format!("not written: the {} wasn't taken", first.setting.label())))
        } else if let Some(why) = reset_needs(w, &failed).filter(|_| !unit) {
            (false, None, Some(why.to_string()))
        } else if same(w.from, w.to) && !w.force {
            (false, None, None)
        } else {
            match backend.write(id, w.setting, w.to) {
                Ok(()) => (true, None, None),
                Err(e) => {
                    failed.push(w);
                    (false, Some(e.clone()), Some(e.to_string()))
                }
            }
        };
        results.push(WriteResult {
            setting: w.setting,
            field: w.field,
            requested: w.to,
            applied: None,
            written,
            ok: error.is_none(),
            error,
            undone: None,
            failure,
        });
    }
    if unit && let Some(first) = failed.first() {
        let what = first.setting.label();
        // A raised core offset that couldn't be put back: the clock limit
        // written before it stays, since it is what caps the card then.
        let mut offset_stuck = false;
        for (w, r) in writes.iter().zip(&mut results).rev().filter(|(_, r)| r.written) {
            r.ok = false;
            if offset_stuck && w.setting == Setting::CoreClockMax {
                r.undone = Some(false);
                r.error = Some(format!(
                    "left in place: the {what} wasn't taken, and the core clock offset couldn't be put back"
                ));
                continue;
            }
            match backend.write(id, w.setting, w.from) {
                Ok(()) => {
                    r.undone = Some(true);
                    r.error = Some(format!("put back: the {what} wasn't taken"));
                }
                Err(e) => {
                    r.undone = Some(false);
                    offset_stuck |= w.setting == Setting::CoreOffset && w.to > w.from;
                    r.error = Some(format!(
                        "still on the card: the {what} wasn't taken, and this couldn't be put back ({e})"
                    ));
                }
            }
        }
    }
    let after = backend.read().into_iter().find(|g| g.id == id);
    for r in &mut results {
        r.applied = after
            .as_ref()
            .and_then(|g| g.control(r.setting).and_then(Control::range))
            .map(|range| range.current);
    }
    Outcome { results, after }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeBackend, FakeGpu};
    use crate::model::Vendor;

    fn ctx() -> Context {
        Context {
            elevated: Some(true),
            experimental: false,
            demo: false,
        }
    }

    fn nvidia() -> GpuReading {
        FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090").reading()
    }

    fn values(pl: Option<f64>, core: Option<f64>, mem: Option<f64>) -> Values {
        Values {
            power_limit_w: pl,
            core_offset_mhz: core,
            mem_offset_mhz: mem,
            ..Values::default()
        }
    }

    #[test]
    fn checks_values_against_the_cards_limits() {
        let gpu = nvidia();
        let none = Blocked::new();
        // The fake RTX 5090: 400-600 W (575 default), core -1000..+1000, memory -2000..+3000.
        let plan =
            plan_change(&gpu, &values(Some(600.0), Some(150.0), None), ctx(), &none).unwrap();
        assert_eq!(plan.writes.len(), 2);
        assert_eq!(plan.writes[0].field, "power_limit_w");
        assert_eq!((plan.writes[0].from, plan.writes[0].to), (575.0, 600.0));
        assert_eq!(plan.writes[1].field, "core_offset_mhz");

        let too_high =
            plan_change(&gpu, &values(Some(601.0), None, None), ctx(), &none).unwrap_err();
        assert_eq!(
            too_high,
            Refusal::Invalid(
                "NVIDIA GeForce RTX 5090 power limit 601 W is above this card's maximum of 600 W"
                    .into()
            )
        );
        let too_low =
            plan_change(&gpu, &values(None, None, Some(-2001.0)), ctx(), &none).unwrap_err();
        assert!(
            too_low
                .message()
                .contains("below this card's minimum of -2000 MHz"),
            "{too_low:?}"
        );
        let fraction =
            plan_change(&gpu, &values(None, Some(12.5), None), ctx(), &none).unwrap_err();
        assert!(
            fraction.message().contains("whole number of MHz"),
            "{fraction:?}"
        );
        let nan = plan_change(&gpu, &values(Some(f64::NAN), None, None), ctx(), &none).unwrap_err();
        assert!(matches!(nan, Refusal::Invalid(_)));
        // Watts may have decimals (NVML takes milliwatts).
        assert!(plan_change(&gpu, &values(Some(512.5), None, None), ctx(), &none).is_ok());
        assert!(matches!(
            plan_change(&gpu, &Values::default(), ctx(), &none),
            Err(Refusal::Invalid(m)) if m.starts_with("nothing to change")
        ));
    }

    #[test]
    fn one_bad_value_refuses_the_whole_change() {
        let gpu = nvidia();
        let r = plan_change(
            &gpu,
            &values(Some(590.0), Some(5000.0), None),
            ctx(),
            &Blocked::new(),
        );
        assert!(matches!(r, Err(Refusal::Invalid(_))));
    }

    #[test]
    fn power_limit_takes_the_cards_own_unit() {
        let amd = FakeGpu::amd("adlx:1", "AMD Radeon RX 9070 XT").reading();
        let none = Blocked::new();
        let ctx = Context {
            experimental: true,
            ..ctx()
        };
        let watts = values(Some(300.0), None, None);
        let r = plan_change(&amd, &watts, ctx, &none).unwrap_err();
        assert_eq!(
            r,
            Refusal::Invalid(
                "AMD Radeon RX 9070 XT states its power limit in percent: send power_limit_pct, not power_limit_w".into()
            )
        );
        let pct = Values {
            power_limit_pct: Some(10.0),
            ..Values::default()
        };
        let plan = plan_change(&amd, &pct, ctx, &none).unwrap();
        assert_eq!(plan.writes[0].field, "power_limit_pct");
        let r = plan_change(&nvidia(), &pct, ctx, &none).unwrap_err();
        assert!(
            r.message().contains("in watts: send power_limit_w"),
            "{r:?}"
        );
        // The fake AMD card works in steps of 2 MHz for its core clock.
        let odd = plan_change(&amd, &values(None, Some(51.0), None), ctx, &none).unwrap_err();
        assert!(odd.message().contains("steps of 2 MHz"), "{odd:?}");
    }

    #[test]
    fn what_can_be_changed_depends_on_rights_and_experimental_drivers() {
        let none = Blocked::new();
        let user = Context {
            elevated: Some(false),
            ..ctx()
        };
        let gpu = nvidia();
        let r = plan_change(&gpu, &values(Some(590.0), None, None), user, &none).unwrap_err();
        assert_eq!(r, Refusal::NeedsAdmin(needs_admin_text().into()));
        let v = view(&gpu, user, &none, None);
        assert!(!v.power_limit.writable && v.power_limit.needs_admin);
        assert_eq!(v.power_limit.reason.as_deref(), Some(needs_admin_text()));
        // Unknown rights (not Windows or Linux): the driver decides.
        let unknown = Context {
            elevated: None,
            ..user
        };
        assert!(plan_change(&gpu, &values(Some(590.0), None, None), unknown, &none).is_ok());

        let amd = FakeGpu::amd("adlx:1", "AMD Radeon RX 9070 XT").reading();
        let r = plan_change(&amd, &values(None, Some(50.0), None), ctx(), &none).unwrap_err();
        assert!(
            matches!(&r, Refusal::Unavailable(m) if m.contains("experimental")),
            "{r:?}"
        );
        let v = view(&amd, ctx(), &none, None);
        assert!(!v.core_offset.writable && !v.core_offset.needs_admin && v.experimental);
        let on = Context {
            experimental: true,
            ..ctx()
        };
        assert!(plan_change(&amd, &values(None, Some(50.0), None), on, &none).is_ok());
        // The fake AMD card has no memory offset: greyed out, never an error elsewhere.
        assert!(!v.mem_offset.supported && v.mem_offset.reason.is_some());
        assert_eq!(v.mem_offset.current, None);
    }

    /// On Linux the page says why, and doesn't tell people to start Candela as
    /// root: a root Candela has its own settings and its page doesn't open.
    #[test]
    #[cfg(not(windows))]
    fn on_linux_the_reason_does_not_send_people_to_root() {
        let text = needs_admin_text();
        assert!(text.contains("only root") && text.contains("your account"), "{text}");
        assert!(!text.contains("run as root"), "{text}");
    }

    #[test]
    fn a_fixed_or_refused_setting_is_greyed_out() {
        let mut gpu = nvidia();
        if let Control::Supported { range, .. } = &mut gpu.power_limit {
            range.min = 80.0;
            range.max = 80.0;
            range.current = 80.0;
        }
        let v = view(&gpu, ctx(), &Blocked::new(), None);
        assert!(!v.power_limit.writable);
        assert_eq!(
            v.power_limit.reason.as_deref(),
            Some("This card's power limit is fixed at 80 W")
        );

        let gpu = nvidia();
        let mut blocked = Blocked::new();
        blocked.insert((gpu.id.clone(), Setting::MemOffset), "not supported".into());
        let v = view(&gpu, ctx(), &blocked, None);
        assert!(v.core_offset.writable && !v.mem_offset.writable);
        let r = plan_change(&gpu, &values(None, None, Some(100.0)), ctx(), &blocked).unwrap_err();
        assert_eq!(
            r,
            Refusal::Unavailable("The driver refused the last change: not supported".into())
        );
    }

    #[test]
    fn views_show_values_set_by_other_programs_as_they_are() {
        let mut fake = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        // As if MSI Afterburner had set +120 MHz and 590 W.
        fake.core.current = 120.0;
        fake.power.current = 590.0;
        let saved = values(Some(600.0), None, None);
        let v = view(&fake.reading(), ctx(), &Blocked::new(), Some(&saved));
        assert_eq!(v.core_offset.current, Some(120.0));
        assert!(v.core_offset.changed && v.power_limit.changed && !v.mem_offset.changed);
        assert_eq!(v.power_limit.saved, Some(600.0));
        assert_eq!(v.core_offset.saved, None);
        assert_eq!(v.vendor, Vendor::Nvidia);
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!(json["power_limit"]["unit"], "W");
        assert_eq!(json["power_limit"]["field"], "power_limit_w");
        assert_eq!(json["core_offset"]["unit"], "MHz");
        assert_eq!(json["vendor"], "nvidia");
    }

    #[test]
    fn executes_writes_and_reports_what_the_card_took() {
        let mut fake = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        // This card takes core offsets in 15 MHz bins.
        fake.core_bins = Some(15.0);
        let mut backend = FakeBackend::new(vec![fake]);
        let log = backend.log();
        let gpu = backend.read().remove(0);
        let plan = plan_change(
            &gpu,
            &values(Some(575.0), Some(100.0), None),
            ctx(),
            &Blocked::new(),
        )
        .unwrap();
        let out = execute(&mut backend, &gpu.id, &plan.writes);
        assert!(out.ok());
        // 575 W is the current value: not written again.
        assert_eq!(
            log.writes(),
            vec![("nvml:GPU-1".to_string(), Setting::CoreOffset, 100.0)]
        );
        assert!(!out.results[0].written && out.results[0].ok);
        assert_eq!(out.results[0].applied, Some(575.0));
        assert!(out.results[1].written);
        assert_eq!(
            out.results[1].applied,
            Some(105.0),
            "the card rounds to its bins"
        );
        assert_eq!(
            out.after.unwrap().core_offset.range().unwrap().current,
            105.0
        );
    }

    #[test]
    fn a_refused_write_stops_the_change_and_puts_the_rest_back() {
        let mut fake = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        fake.refuse = Some((
            Setting::MemOffset,
            WriteError::NoPermission("no permission".into()),
        ));
        let mut backend = FakeBackend::new(vec![fake]);
        let log = backend.log();
        let gpu = backend.read().remove(0);
        let v = Values { temp_target_c: Some(80.0), ..values(Some(590.0), None, Some(500.0)) };
        let plan = plan_change(&gpu, &v, ctx(), &Blocked::new()).unwrap();
        let out = execute(&mut backend, &gpu.id, &plan.writes);
        assert!(!out.ok());
        // The power limit took, then went back to what the card had.
        let power = &out.results[0];
        assert!(power.written && !power.ok);
        assert_eq!(power.undone, Some(true));
        assert_eq!(power.applied, Some(575.0));
        assert_eq!(power.error.as_deref(), Some("put back: the memory clock offset wasn't taken"));
        let mem = &out.results[1];
        assert!(!mem.ok && !mem.written && mem.undone.is_none());
        assert_eq!(mem.error.as_deref(), Some("no permission"));
        assert_eq!(mem.applied, Some(0.0), "the card kept its value");
        assert!(mem.failure.as_ref().unwrap().blocks());
        // Nothing after the refused write was sent.
        let temp = &out.results[2];
        assert!(!temp.ok && !temp.written && temp.failure.is_none());
        assert_eq!(temp.error.as_deref(), Some("not written: the memory clock offset wasn't taken"));
        assert_eq!(
            log.writes(),
            [(gpu.id.clone(), Setting::PowerLimit, 590.0), (gpu.id.clone(), Setting::PowerLimit, 575.0)]
        );
    }

    /// The scenario of the review: a kept limit and raised offset. Whatever
    /// write the driver refuses, the offset is never on the card without its
    /// limit.
    #[test]
    fn a_raised_offset_never_stays_without_its_limit() {
        let tuned = Values {
            core_offset_mhz: Some(150.0),
            core_clock_max_mhz: Some(1950.0),
            ..Values::default()
        };
        let offset_of = |b: &mut FakeBackend| b.read().remove(0).core_offset.range().unwrap().current;
        // The limit's write fails: the offset isn't sent.
        let mut backend = FakeBackend::new(vec![FakeGpu::nvidia_3090("nvml:GPU-1", "RTX 3090")]);
        let log = backend.log();
        log.refuse_value(Some((Setting::CoreClockMax, 1950.0)));
        let gpu = backend.read().remove(0);
        for plan in [
            plan_change(&gpu, &tuned, ctx(), &Blocked::new()).unwrap(),
            plan_start(&gpu, &tuned, ctx(), &Blocked::new()),
        ] {
            let out = execute(&mut backend, &gpu.id, &plan.writes);
            assert!(!out.ok());
            assert!(log.writes().is_empty(), "{:?}", log.writes());
            assert_eq!(offset_of(&mut backend), 0.0);
        }
        // The offset's write fails: the limit goes again (to no limit, as before).
        log.refuse_value(Some((Setting::CoreOffset, 150.0)));
        let plan = plan_start(&gpu, &tuned, ctx(), &Blocked::new());
        let out = execute(&mut backend, &gpu.id, &plan.writes);
        assert!(!out.ok());
        assert_eq!(out.results[0].undone, Some(true));
        assert_eq!(
            log.writes(),
            [(gpu.id.clone(), Setting::CoreClockMax, 1950.0), (gpu.id.clone(), Setting::CoreClockMax, NO_LIMIT)]
        );
        // A value that couldn't be put back says so.
        log.refuse_value(None);
        let mut backend = FakeBackend::new(vec![FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090")]);
        let log = backend.log();
        let gpu = backend.read().remove(0);
        // The power limit is taken at 590 W and refused at 575 W (the way back).
        log.refuse_value(Some((Setting::PowerLimit, 575.0)));
        let mut writes = plan_change(&gpu, &values(Some(590.0), None, Some(500.0)), ctx(), &Blocked::new()).unwrap().writes;
        writes[1].to = 9000.0; // beyond what the driver takes
        let out = execute(&mut backend, &gpu.id, &writes);
        assert_eq!(out.results[0].undone, Some(false));
        assert_eq!(out.results[0].applied, Some(590.0));
        assert!(out.results[0].error.as_deref().unwrap().starts_with("still on the card"), "{:?}", out.results[0].error);
    }

    /// A later write fails and the raised offset can't be put back: the limit
    /// written before it stays on the card.
    #[test]
    fn the_limit_stays_while_a_raised_offset_cant_be_put_back() {
        let tuned = Values {
            core_offset_mhz: Some(150.0),
            core_clock_max_mhz: Some(1950.0),
            mem_offset_mhz: Some(500.0),
            ..Values::default()
        };
        let mut backend = FakeBackend::new(vec![FakeGpu::nvidia_3090("nvml:GPU-1", "RTX 3090")]);
        let log = backend.log();
        let gpu = backend.read().remove(0);
        let mut writes = plan_change(&gpu, &tuned, ctx(), &Blocked::new()).unwrap().writes;
        let mem = writes.iter().position(|w| w.setting == Setting::MemOffset).unwrap();
        let limit = writes.iter().position(|w| w.setting == Setting::CoreClockMax).unwrap();
        let offset = writes.iter().position(|w| w.setting == Setting::CoreOffset).unwrap();
        assert!(limit < offset && offset < mem, "{writes:?}");
        writes[mem].to = 90000.0; // beyond what the driver takes
        // The way back of the offset is refused.
        log.refuse_value(Some((Setting::CoreOffset, 0.0)));
        let out = execute(&mut backend, &gpu.id, &writes);
        assert!(!out.ok());
        assert_eq!(out.results[offset].undone, Some(false));
        assert_eq!(out.results[limit].undone, Some(false));
        assert!(out.results[limit].error.as_deref().unwrap().starts_with("left in place"), "{:?}", out.results[limit].error);
        assert!(
            !log.writes().iter().any(|w| w.1 == Setting::CoreClockMax && w.2 == NO_LIMIT),
            "{:?}",
            log.writes()
        );
    }

    /// At start, a limit that can't be applied takes its raised offset along;
    /// the other saved values still go on.
    #[test]
    fn apply_at_start_drops_the_offset_with_its_limit() {
        let gpu = nvidia();
        let saved = Values {
            core_offset_mhz: Some(150.0),
            core_clock_max_mhz: Some(1950.0),
            ..values(Some(590.0), None, None)
        };
        let mut blocked = Blocked::new();
        blocked.insert((gpu.id.clone(), Setting::CoreClockMax), "not supported".into());
        let plan = plan_start(&gpu, &saved, ctx(), &blocked);
        assert_eq!(plan.writes.iter().map(|w| w.setting).collect::<Vec<_>>(), [Setting::PowerLimit]);
        assert!(plan.skipped.iter().any(|s| s.starts_with("core clock offset: not applied without the core clock limit")), "{:?}", plan.skipped);
        // A limit that no longer fits the card does the same.
        let low = Values { core_clock_max_mhz: Some(100.0), ..saved.clone() };
        let plan = plan_start(&gpu, &low, ctx(), &Blocked::new());
        assert_eq!(plan.writes.iter().map(|w| w.setting).collect::<Vec<_>>(), [Setting::PowerLimit]);
        // An offset saved without a limit (the user's own overclock), a lowered
        // one, and one saved with no limit are the user's values as they are.
        let alone = Values { core_clock_max_mhz: None, ..saved.clone() };
        assert_eq!(plan_start(&gpu, &alone, ctx(), &blocked).writes.len(), 2);
        let down = Values { core_offset_mhz: Some(-50.0), ..saved };
        assert!(plan_start(&gpu, &down, ctx(), &blocked).writes.iter().any(|w| w.setting == Setting::CoreOffset));
    }

    /// AMD: a lowered voltage goes after the lowered clock it was found for,
    /// and not at all without it.
    #[test]
    fn a_lowered_voltage_follows_its_lowered_clock() {
        let on = Context { experimental: true, ..ctx() };
        let mut backend = FakeBackend::new(vec![FakeGpu::amd("adlx:1", "AMD Radeon RX 7900 XTX")]);
        let log = backend.log();
        let gpu = backend.read().remove(0);
        let balanced = Values { voltage_mv: Some(1050.0), core_offset_mhz: Some(-100.0), ..Values::default() };
        for plan in [
            plan_change(&gpu, &balanced, on, &Blocked::new()).unwrap(),
            plan_start(&gpu, &balanced, on, &Blocked::new()),
        ] {
            assert_eq!(
                plan.writes.iter().map(|w| w.setting).collect::<Vec<_>>(),
                [Setting::CoreOffset, Setting::Voltage]
            );
        }
        // The clock's write fails: the voltage isn't sent.
        log.refuse_value(Some((Setting::CoreOffset, -100.0)));
        let plan = plan_start(&gpu, &balanced, on, &Blocked::new());
        assert!(!execute(&mut backend, &gpu.id, &plan.writes).ok());
        assert!(log.writes().is_empty(), "{:?}", log.writes());
        // The clock can't be planned: the voltage is left out with it.
        let mut blocked = Blocked::new();
        blocked.insert((gpu.id.clone(), Setting::CoreOffset), "refused".into());
        let plan = plan_start(&gpu, &balanced, on, &blocked);
        assert!(plan.writes.is_empty(), "{:?}", plan.writes);
        assert!(plan.skipped.iter().any(|s| s.starts_with("core voltage: not applied without the lower core clock")), "{:?}", plan.skipped);
        // The way back: the voltage up before the clock.
        log.refuse_value(None);
        let plan = plan_change(&gpu, &balanced, on, &Blocked::new()).unwrap();
        assert!(execute(&mut backend, &gpu.id, &plan.writes).ok());
        let tuned = backend.read().remove(0);
        let plan = plan_reset(&tuned, on, &Blocked::new()).unwrap();
        assert_eq!(
            plan.writes.iter().map(|w| (w.setting, w.to)).collect::<Vec<_>>(),
            [(Setting::Voltage, 1150.0), (Setting::CoreOffset, 0.0)]
        );
    }

    #[test]
    fn reset_writes_the_defaults_of_changed_values_only() {
        let mut fake = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        fake.power.current = 600.0;
        fake.mem.current = 1000.0;
        // Only values the driver reports (the clock limit is always written; see
        // values_the_driver_cant_report_are_always_written).
        fake.extra.clear();
        let mut backend = FakeBackend::new(vec![fake]);
        let log = backend.log();
        let gpu = backend.read().remove(0);
        let plan = plan_reset(&gpu, ctx(), &Blocked::new()).unwrap();
        assert_eq!(
            plan.writes
                .iter()
                .map(|w| (w.field, w.to))
                .collect::<Vec<_>>(),
            [("power_limit_w", 575.0), ("mem_offset_mhz", 0.0)]
        );
        let out = execute(&mut backend, &gpu.id, &plan.writes);
        assert!(out.ok());
        assert_eq!(log.writes().len(), 2);
        let after = out.after.unwrap();
        assert_eq!(after.power_limit.range().unwrap().current, 575.0);
        assert_eq!(after.mem_offset.range().unwrap().current, 0.0);
        // At the defaults already: nothing to write.
        assert!(
            plan_reset(&after, ctx(), &Blocked::new())
                .unwrap()
                .writes
                .is_empty()
        );
        // Without admin mode the reset is refused before anything is written.
        let user = Context {
            elevated: Some(false),
            ..ctx()
        };
        assert!(matches!(
            plan_reset(&gpu, user, &Blocked::new()),
            Err(Refusal::NeedsAdmin(_))
        ));
    }

    #[test]
    fn apply_at_start_skips_what_no_longer_fits() {
        let gpu = nvidia();
        let none = Blocked::new();
        // 590 W fits; +1500 MHz is beyond this card (a different card or driver now).
        let saved = values(Some(590.0), Some(1500.0), Some(0.0));
        let plan = plan_start(&gpu, &saved, ctx(), &none);
        assert_eq!(plan.writes.len(), 1);
        assert_eq!(
            (plan.writes[0].field, plan.writes[0].to),
            ("power_limit_w", 590.0)
        );
        assert_eq!(plan.skipped.len(), 1, "{:?}", plan.skipped);
        assert!(plan.skipped[0].contains("above this card's maximum"));
        // Memory offset 0 is what the card has: nothing to write, nothing skipped.
        let user = Context {
            elevated: Some(false),
            ..ctx()
        };
        let plan = plan_start(&gpu, &saved, user, &none);
        assert!(plan.writes.is_empty());
        assert!(
            plan.skipped
                .iter()
                .all(|s| s.contains(needs_admin_text()) || s.contains("maximum"))
        );
    }

    #[test]
    fn extra_settings_follow_the_same_rules() {
        let none = Blocked::new();
        let gpu = nvidia();
        // The fake RTX 5090: a core clock limit of 600-3090 MHz (3090: none) and a
        // target temperature of 65-88 °C.
        let v = Values {
            core_clock_max_mhz: Some(2400.0),
            temp_target_c: Some(80.0),
            ..Values::default()
        };
        let plan = plan_change(&gpu, &v, ctx(), &none).unwrap();
        assert_eq!(
            plan.writes
                .iter()
                .map(|w| (w.setting, w.to))
                .collect::<Vec<_>>(),
            [(Setting::CoreClockMax, 2400.0), (Setting::TempTarget, 80.0)]
        );
        let low = Values {
            core_clock_max_mhz: Some(500.0),
            ..Values::default()
        };
        let r = plan_change(&gpu, &low, ctx(), &none).unwrap_err();
        assert!(r.message().contains("minimum of 600 MHz"), "{r:?}");
        // An AMD-only setting on an NVIDIA card is refused, never ignored.
        let volts = Values {
            voltage_mv: Some(1000.0),
            ..Values::default()
        };
        let r = plan_change(&gpu, &volts, ctx(), &none).unwrap_err();
        assert!(
            matches!(&r, Refusal::Unavailable(m) if m.contains("no core voltage")),
            "{r:?}"
        );
        // The view lists the extra settings by key, next to the base three.
        let json = serde_json::to_value(view(&gpu, ctx(), &none, None)).unwrap();
        assert_eq!(json["core_clock_max"]["field"], "core_clock_max_mhz");
        assert_eq!(json["core_clock_max"]["unreported"], true);
        assert_eq!(json["temp_target"]["unit"], "°C");
        assert_eq!(json["temp_target"]["default"], serde_json::Value::Null);
        assert_eq!(json["temp_target"]["changed"], false);
        assert!(json.get("voltage").is_none());

        // AMD: undervolt in the card's steps, zero RPM as 0 or 1.
        let amd = FakeGpu::amd("adlx:1", "AMD Radeon RX 7900 XTX").reading();
        let on = Context {
            experimental: true,
            ..ctx()
        };
        let v = Values {
            voltage_mv: Some(1080.0),
            zero_rpm: Some(0.0),
            ..Values::default()
        };
        assert_eq!(plan_change(&amd, &v, on, &none).unwrap().writes.len(), 2);
        let odd = Values {
            voltage_mv: Some(1082.0),
            ..Values::default()
        };
        let r = plan_change(&amd, &odd, on, &none).unwrap_err();
        assert!(r.message().contains("steps of 5 mV"), "{r:?}");
        let half = Values {
            zero_rpm: Some(0.5),
            ..Values::default()
        };
        assert!(plan_change(&amd, &half, on, &none).is_err());
        let tdc = Values {
            tdc_limit_pct: Some(5.0),
            ..Values::default()
        };
        let r = plan_change(&amd, &tdc, on, &none).unwrap_err();
        assert!(matches!(r, Refusal::Unavailable(_)), "{r:?}");
    }

    #[test]
    fn values_the_driver_cant_report_are_always_written() {
        let mut backend = FakeBackend::new(vec![FakeGpu::nvidia(
            "nvml:GPU-1",
            "NVIDIA GeForce RTX 5090",
        )]);
        let log = backend.log();
        let gpu = backend.read().remove(0);
        // Candela thinks there is no limit; another program may have set one,
        // so "no limit" is written anyway.
        let none = Values {
            core_clock_max_mhz: Some(NO_LIMIT),
            ..Values::default()
        };
        let plan = plan_change(&gpu, &none, ctx(), &Blocked::new()).unwrap();
        let out = execute(&mut backend, &gpu.id, &plan.writes);
        assert!(out.results[0].written);
        assert_eq!(log.writes(), [(gpu.id.clone(), Setting::CoreClockMax, NO_LIMIT)]);
        // Reset writes no limit too (explicitly, never a number), and leaves
        // alone the target temperature, which is at the value first read.
        let plan = plan_reset(&gpu, ctx(), &Blocked::new()).unwrap();
        assert_eq!(
            plan.writes.iter().map(|w| (w.setting, w.to)).collect::<Vec<_>>(),
            [(Setting::CoreClockMax, NO_LIMIT)]
        );
        // A target temperature raised since: Reset puts back the one first read.
        backend.write(&gpu.id, Setting::TempTarget, 87.0).unwrap();
        let raised = backend.read().remove(0);
        let plan = plan_reset(&raised, ctx(), &Blocked::new()).unwrap();
        assert_eq!(
            plan.writes.iter().map(|w| (w.setting, w.to)).collect::<Vec<_>>(),
            [(Setting::CoreClockMax, NO_LIMIT), (Setting::TempTarget, 83.0)]
        );
        // No limit is only NVIDIA's clock limit: anywhere else it is no number.
        let odd = Values { power_limit_w: Some(NO_LIMIT), ..Values::default() };
        assert!(plan_change(&gpu, &odd, ctx(), &Blocked::new()).unwrap_err().message().contains("must be a number"));
        // So does Apply at start.
        let plan = plan_start(&gpu, &none, ctx(), &Blocked::new());
        assert_eq!(plan.writes.len(), 1);
    }

    #[test]
    fn a_clock_limit_is_set_before_a_raised_offset_and_removed_after_it() {
        let gpu = nvidia();
        let none = Blocked::new();
        let tuned = Values {
            core_offset_mhz: Some(150.0),
            core_clock_max_mhz: Some(2600.0),
            ..Values::default()
        };
        let plan = plan_change(&gpu, &tuned, ctx(), &none).unwrap();
        assert_eq!(
            plan.writes.iter().map(|w| w.setting).collect::<Vec<_>>(),
            [Setting::CoreClockMax, Setting::CoreOffset]
        );
        let plan = plan_start(&gpu, &tuned, ctx(), &none);
        assert_eq!(
            plan.writes.iter().map(|w| w.setting).collect::<Vec<_>>(),
            [Setting::CoreClockMax, Setting::CoreOffset]
        );
        // Undoing it (the trial's write-back): the offset first, then no limit.
        let back = Values {
            core_offset_mhz: Some(0.0),
            core_clock_max_mhz: Some(NO_LIMIT),
            ..Values::default()
        };
        let plan = plan_change(&gpu, &back, ctx(), &none).unwrap();
        assert_eq!(
            plan.writes.iter().map(|w| w.setting).collect::<Vec<_>>(),
            [Setting::CoreOffset, Setting::CoreClockMax]
        );
        // As the card is then: +150 on it moved the limit's span to 750..3240.
        // No limit goes as no limit, after the offset.
        let mut tuned_card = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        tuned_card.core.current = 150.0;
        tuned_card.value_mut(Setting::CoreClockMax).unwrap().current = 2600.0;
        let plan = plan_change(&tuned_card.reading(), &back, ctx(), &none).unwrap();
        assert_eq!(
            plan.writes.iter().map(|w| (w.setting, w.to)).collect::<Vec<_>>(),
            [(Setting::CoreOffset, 0.0), (Setting::CoreClockMax, NO_LIMIT)]
        );
        // A number is a limit at that clock, offset in the change or not.
        let cap = Values {
            core_clock_max_mhz: Some(3090.0),
            ..Values::default()
        };
        let plan = plan_change(&tuned_card.reading(), &cap, ctx(), &none).unwrap();
        assert_eq!(plan.writes[0].to, 3090.0);
        let with_offset = Values { core_offset_mhz: Some(0.0), ..cap };
        let plan = plan_change(&tuned_card.reading(), &with_offset, ctx(), &none).unwrap();
        assert_eq!(
            plan.writes.iter().map(|w| (w.setting, w.to)).collect::<Vec<_>>(),
            [(Setting::CoreClockMax, 3090.0), (Setting::CoreOffset, 0.0)],
            "a limit goes first"
        );
    }

    /// Finding A of the review: at +15 (span 255..2145) a limit of 2130 is
    /// saved with its offset. Applied again from offset 0 (Apply at start, a
    /// preset, a trial's undo) it stays a limit of 2130, written before the
    /// offset; it never becomes no limit at the top 2130 has at +0.
    #[test]
    fn a_limit_at_the_top_of_another_offsets_span_stays_a_limit() {
        let mut backend = FakeBackend::new(vec![FakeGpu::nvidia_3090("nvml:GPU-1", "RTX 3090")]);
        let log = backend.log();
        let gpu = backend.read().remove(0);
        let saved = Values {
            core_offset_mhz: Some(15.0),
            core_clock_max_mhz: Some(2130.0),
            ..Values::default()
        };
        for plan in [
            plan_change(&gpu, &saved, ctx(), &Blocked::new()).unwrap(),
            plan_start(&gpu, &saved, ctx(), &Blocked::new()),
        ] {
            assert_eq!(
                plan.writes.iter().map(|w| (w.setting, w.to)).collect::<Vec<_>>(),
                [(Setting::CoreClockMax, 2130.0), (Setting::CoreOffset, 15.0)]
            );
        }
        let plan = plan_start(&gpu, &saved, ctx(), &Blocked::new());
        let out = execute(&mut backend, &gpu.id, &plan.writes);
        assert!(out.ok(), "{out:?}");
        let r = out.after.unwrap().control(Setting::CoreClockMax).and_then(Control::range).cloned().unwrap();
        assert_eq!((r.current, r.max), (2130.0, 2145.0), "a limit of 2130 under +15");
        assert!(log.writes().iter().all(|w| !is_no_limit(w.2)));
        // The view shows it as the limit, and no limit as no limit.
        let view = control_view(&backend.read().remove(0), Setting::CoreClockMax, ctx(), &Blocked::new(), Some(&saved));
        assert!(view.takes_no_limit && !view.no_limit && view.changed);
        assert_eq!((view.current, view.saved), (Some(2130.0), Some(2130.0)));
        backend.write(&gpu.id, Setting::CoreClockMax, NO_LIMIT).unwrap();
        let unlimited = Values { core_clock_max_mhz: Some(NO_LIMIT), ..Values::default() };
        let view = control_view(&backend.read().remove(0), Setting::CoreClockMax, ctx(), &Blocked::new(), Some(&unlimited));
        assert!(view.no_limit && !view.changed && view.saved_no_limit);
        assert_eq!((view.current, view.saved), (Some(2145.0), None));
    }

    /// "No limit" is `null` in JSON, a number a limit, and a field left out
    /// leaves the limit alone.
    #[test]
    fn no_limit_is_null_in_json() {
        let v: Values = serde_json::from_str(r#"{"core_clock_max_mhz": null, "core_offset_mhz": 15}"#).unwrap();
        assert_eq!(v.core_clock_max_mhz, Some(NO_LIMIT));
        assert_eq!(serde_json::to_string(&v).unwrap(), r#"{"core_offset_mhz":15.0,"core_clock_max_mhz":null}"#);
        let v: Values = serde_json::from_str(r#"{"core_clock_max_mhz": 2130}"#).unwrap();
        assert_eq!(v.core_clock_max_mhz, Some(2130.0));
        let v: Values = serde_json::from_str(r#"{"core_offset_mhz": 15}"#).unwrap();
        assert_eq!(v.core_clock_max_mhz, None);
        assert_eq!(serde_json::to_string(&v).unwrap(), r#"{"core_offset_mhz":15.0}"#);
    }

    #[test]
    fn amounts_read_naturally() {
        assert_eq!(amount(1.0, Unit::Toggle), "on");
        assert_eq!(amount(0.0, Unit::Toggle), "off");
        assert_eq!(amount(1080.0, Unit::Millivolt), "1080 mV");
        assert_eq!(amount(575.0, Unit::Watt), "575 W");
        assert_eq!(amount(512.25, Unit::Watt), "512.25 W");
        assert_eq!(amount(-100.0, Unit::Mhz), "-100 MHz");
        assert_eq!(amount(15.0, Unit::Percent), "15 %");
    }
}
