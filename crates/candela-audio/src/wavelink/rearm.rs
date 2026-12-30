//! Re-arming, the part without the connection: which effects a re-arm switches,
//! which remembered ones aren't there or are left out, which came up off, and
//! which effects Candela doesn't remember yet.
//!
//! The method (switch each effect that should be on off and on again, read the
//! switches back, switch on any that came up off, retry with growing delays) is
//! Candela's, from the survey of option A; the switch itself is wavelink-ts's
//! (<https://github.com/Raphiiko/wavelink-ts>, commit 5fef568416, MIT, see `mod.rs`
//! for the licence): `src/client.ts` (`setChannelEffectEnabled`,
//! `setInputEffectEnabled`).

use super::model::{EffectKey, Owner, Snapshot};
use super::service::Wanted;

/// What a re-arm does with what Candela remembers and what Wave Link lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Wanted on and listed: switched off and on again.
    pub targets: Vec<EffectKey>,
    /// Wanted on, but the effect, its channel or its input isn't listed, or Wave
    /// Link says the effect can't run.
    pub missing: Vec<EffectKey>,
    /// Wanted on, but on a channel or input re-arms leave out: left alone, and
    /// not waited for.
    pub left_out: Vec<EffectKey>,
}

/// The plan for these remembered effects, leaving out the effects of the
/// `excluded` channels and inputs.
pub(crate) fn plan(wanted: &[Wanted], excluded: &[Owner], snapshot: &Snapshot) -> Plan {
    let mut plan = Plan::default();
    for w in wanted.iter().filter(|w| w.on) {
        if excluded.contains(&w.key.owner) {
            plan.left_out.push(w.key.clone());
            continue;
        }
        match snapshot.effect(&w.key) {
            Some(effect) if effect.supported => plan.targets.push(w.key.clone()),
            _ => plan.missing.push(w.key.clone()),
        }
    }
    plan
}

/// The effects of `keys` that Wave Link doesn't list as on.
pub(crate) fn still_off(keys: &[EffectKey], snapshot: &Snapshot) -> Vec<EffectKey> {
    keys.iter().filter(|k| !snapshot.effect(k).is_some_and(|e| e.on)).cloned().collect()
}

/// Effects Wave Link lists (and can run) that Candela doesn't remember yet, with
/// their switches now: the defaults to remember.
pub(crate) fn unknown(wanted: &[Wanted], snapshot: &Snapshot) -> Vec<Wanted> {
    snapshot
        .effects()
        .into_iter()
        .filter(|(key, effect)| effect.supported && !wanted.iter().any(|w| w.key == *key))
        .map(|(key, effect)| Wanted { key, on: effect.on })
        .collect()
}

/// An effect's name for the card: as Wave Link lists it, or its id.
pub(crate) fn name(key: &EffectKey, snapshot: &Snapshot) -> String {
    snapshot.effect(key).map_or_else(|| key.effect.clone(), |e| e.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot() -> Snapshot {
        let mut s = Snapshot::default();
        s.set_channels(&json!({"channels": [
            {"id": "mic", "name": "Mic", "effects": [
                {"id": "vf", "name": "Voice Focus", "isEnabled": true},
                {"id": "eq", "name": "EQ", "isEnabled": false},
                {"id": "gpu", "name": "GPU noise removal", "isEnabled": true, "isSupported": false}
            ]}
        ]}));
        s.set_devices(&json!({"inputDevices": [
            {"id": "wave3", "name": "Wave:3", "inputs": [{"id": "in1", "name": "Wave:3", "effects": [{"id": "nr", "name": "Noise removal", "isEnabled": true}]}]}
        ]}));
        s
    }

    #[test]
    fn a_re_arm_switches_what_should_be_on_and_is_there() {
        let s = snapshot();
        let wanted = vec![
            Wanted { key: EffectKey::channel("mic", "vf"), on: true },
            Wanted { key: EffectKey::channel("mic", "eq"), on: true },
            Wanted { key: EffectKey::channel("mic", "gpu"), on: true },
            Wanted { key: EffectKey::input("wave3", "in1", "nr"), on: false },
            Wanted { key: EffectKey::channel("gone", "vf"), on: true },
        ];
        let p = plan(&wanted, &[], &s);
        // Off in Wave Link but wanted on: switched too (it comes on).
        assert_eq!(p.targets, vec![EffectKey::channel("mic", "vf"), EffectKey::channel("mic", "eq")]);
        // Can't run, or its channel isn't there; the one wanted off is left alone.
        assert_eq!(p.missing, vec![EffectKey::channel("mic", "gpu"), EffectKey::channel("gone", "vf")]);
        assert!(p.left_out.is_empty());
        assert_eq!(still_off(&p.targets, &s), vec![EffectKey::channel("mic", "eq")]);
        assert_eq!(still_off(&[EffectKey::channel("gone", "vf")], &s), vec![EffectKey::channel("gone", "vf")]);
        assert_eq!(name(&EffectKey::channel("mic", "eq"), &s), "EQ");
        assert_eq!(name(&EffectKey::channel("gone", "vf"), &s), "vf");
    }

    #[test]
    fn a_channel_or_input_left_out_is_neither_switched_nor_waited_for() {
        let s = snapshot();
        let wanted = vec![
            Wanted { key: EffectKey::channel("mic", "vf"), on: true },
            Wanted { key: EffectKey::channel("mic", "gpu"), on: true },
            Wanted { key: EffectKey::input("wave3", "in1", "nr"), on: true },
            Wanted { key: EffectKey::channel("gone", "vf"), on: true },
        ];
        // The input left out: only the channel's effect is switched.
        let p = plan(&wanted, &[Owner::input("wave3", "in1")], &s);
        assert_eq!(p.targets, vec![EffectKey::channel("mic", "vf")]);
        assert_eq!(p.left_out, vec![EffectKey::input("wave3", "in1", "nr")]);
        // The channel left out too: nothing switched, and its effect that can't run
        // isn't counted missing. A channel that isn't listed can be left out as well.
        let excluded = [Owner::input("wave3", "in1"), Owner::channel("mic"), Owner::channel("gone")];
        let p = plan(&wanted, &excluded, &s);
        assert!(p.targets.is_empty() && p.missing.is_empty(), "{p:?}");
        assert_eq!(p.left_out.len(), 4);
        // An input is told apart by its device: another device's input of the same
        // id isn't left out.
        let p = plan(&wanted, &[Owner::input("usb", "in1")], &s);
        assert_eq!(p.targets, vec![EffectKey::channel("mic", "vf"), EffectKey::input("wave3", "in1", "nr")]);
    }

    #[test]
    fn effects_seen_first_are_remembered_as_they_are() {
        let s = snapshot();
        let wanted = vec![Wanted { key: EffectKey::channel("mic", "vf"), on: false }];
        // The one remembered keeps what was remembered; one that can't run waits.
        assert_eq!(
            unknown(&wanted, &s),
            vec![
                Wanted { key: EffectKey::channel("mic", "eq"), on: false },
                Wanted { key: EffectKey::input("wave3", "in1", "nr"), on: true },
            ]
        );
    }
}
