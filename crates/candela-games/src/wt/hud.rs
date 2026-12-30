//! Reading War Thunder's HUD damage messages (`/hudmsg`): who did what to whom.
//!
//! The game writes every message in the player's language as
//! `<attacker> (<vehicle>) <phrase> <target> (<vehicle>)` (or without a target,
//! such as `<player> (<vehicle>) has crashed.`). Names may carry a squadron tag
//! (`=TAG= Name`, `[TAG] Name`, `^TAG^ Name`) and platform marks (`⋇Name`); vehicle
//! names may contain parentheses themselves (`ITP (M-1)`). AI units have no player
//! name: they appear as the bare unit name (`ZSU-23-4V`) or `(unit)`, as attacker
//! or target. Messages are matched by structure: where the player's name stands
//! decides who did what, and the phrase next to it ([`super::phrases`]) decides
//! what. The structure alone tells some of it in any language: a message in which
//! someone does something unknown to the player still counts as a hit taken, a name
//! in quotation marks after the player is an award's, and a kill phrase that ends
//! as a sentence instead of naming a target (`shot down by air defense.`) is the
//! player's own loss. Messages about everyone else (other players' kills) give
//! nothing.

use super::phrases::Phrases;

/// What a phrase between the names means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verb {
    /// Shot down or destroyed the target.
    Kill,
    /// Set the target on fire.
    Fire,
    /// Critically damaged the target.
    Critical,
    /// Severely damaged the target.
    Severe,
    /// The subject was destroyed without an attacker (crashed, wrecked, air defence).
    Destroyed,
    /// The subject earned an award (`%s`).
    Achievement,
    /// The subject delivered the first strike of the battle.
    FirstStrike,
    /// Known but uninteresting (respawned, left the vehicle, disconnected).
    Other,
}

impl Verb {
    /// Whether the phrase ends the message (no target follows).
    pub(super) fn ends_message(self) -> bool {
        matches!(
            self,
            Verb::Destroyed | Verb::Achievement | Verb::FirstStrike | Verb::Other
        )
    }
}

/// Something that happened to or by the player.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HudEvent {
    /// The player destroyed something.
    Kill,
    /// The player damaged or set fire to something.
    Hit,
    /// Something damaged the player (severity 0.5, or 1.0 for severe damage).
    HitTaken(f32),
    /// Something set the player on fire.
    Fire,
    /// The player was destroyed (shot down, crashed, wrecked).
    Destroyed,
    /// The player earned an award.
    Achievement(String),
}

/// What one message means for the player.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Outcome {
    pub events: Vec<HudEvent>,
    /// The player's vehicle as the message names it (`Tiger E`).
    pub vehicle: Option<String>,
    /// The message is about the player, but its phrase is not known.
    pub unknown_phrase: bool,
}

/// Removes zero-width characters and turns every run of spaces (tabs,
/// no-break spaces, line breaks) into a single space.
pub(crate) fn clean(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut space = false;
    for c in msg.chars() {
        if matches!(c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{feff}') {
            continue;
        }
        if c.is_whitespace() || c.is_control() {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.push(c);
    }
    out
}

/// Splits `<subject> (<vehicle>) <rest>` at the first ` (` whose parenthesis
/// closes (vehicle names may contain parentheses).
pub(crate) fn split_subject(msg: &str) -> Option<(&str, &str, &str)> {
    let open = msg.find(" (")? + 1;
    let mut depth = 0usize;
    for (i, c) in msg[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    let close = open + i;
                    let subject = msg[..open].trim();
                    if subject.is_empty() {
                        return None;
                    }
                    return Some((subject, &msg[open + 1..close], msg[close + 1..].trim()));
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits `<phrase> <target> (<vehicle>)` at the parenthesis that closes the text,
/// giving the part before it and the vehicle.
fn split_object(rest: &str) -> Option<(&str, &str)> {
    if !rest.ends_with(')') {
        return None;
    }
    let mut depth = 0usize;
    for (i, c) in rest.char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    let before = rest[..i].trim_end();
                    return (!before.is_empty()).then(|| (before, &rest[i + 1..rest.len() - 1]));
                }
            }
            _ => {}
        }
    }
    None
}

/// A name without leading marks such as `⋇`, `*` or `▄`.
fn bare(s: &str) -> &str {
    s.trim_start_matches(|c: char| !c.is_alphanumeric())
}

/// The player's name as it stands in messages: the last word of the setting (a
/// squadron tag before it is ignored), without marks or a platform suffix
/// (`=TAG= ⋇Name@psn` → `name`). The game cuts `@psn`, `@live`, `@steam` and
/// `@epic` from the names it shows.
fn wanted_name(player: &str) -> String {
    let last = bare(player.split_whitespace().last().unwrap_or(player));
    last.split('@').next().unwrap_or(last).to_lowercase()
}

/// Whether one name token (`⋇glimworm`, `Name@psn`) is the player.
fn token_matches(token: &str, player: &str) -> bool {
    let want = wanted_name(player);
    if want.is_empty() {
        return false;
    }
    let got = bare(token).to_lowercase();
    got == want || got.strip_prefix(&want).is_some_and(|r| r.starts_with('@'))
}

/// The icons the game puts before console and PC players' names.
const PLATFORM_ICONS: [char; 3] = ['⋇', '⋊', '⋆'];

/// Whether a word is a squadron tag or a platform icon rather than a name or part
/// of a phrase: it begins and ends with something other than a letter or digit
/// (`=TAG=`, `[TAG]`, `^TAG^`, `*TAG*`, `┺TAG┻`) but is not a `(unit)`, or it is a
/// lone platform icon. Other single characters belong to phrases (Korean `격추 ↓`).
fn is_mark(token: &str) -> bool {
    let mut chars = token.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    match chars.last() {
        None => PLATFORM_ICONS.contains(&first),
        Some(last) => {
            !first.is_alphanumeric() && !last.is_alphanumeric() && first != '(' && last != ')'
        }
    }
}

/// Whether the name part of a message (`=TAG= Name`, `[TAG] ⋇Name`) is the player:
/// the player's name, with nothing but tags and marks before it.
pub(crate) fn name_matches(segment: &str, player: &str) -> bool {
    let p = player.trim();
    if p.is_empty() {
        return false;
    }
    let seg = segment.trim();
    if seg.to_lowercase() == p.to_lowercase() {
        return true;
    }
    let mut words: Vec<&str> = seg.split_whitespace().collect();
    let Some(last) = words.pop() else {
        return false;
    };
    words.iter().all(|w| is_mark(w)) && token_matches(last, p)
}

/// Splits a message that ends with a named target, `<…> <phrase> [TAG] <name>
/// (<vehicle>)`, into the text before the target's tags, the target's name and its
/// vehicle. AI targets (no name, or no vehicle) give `None`.
fn split_target(msg: &str) -> Option<(&str, &str, &str)> {
    let (before, vehicle) = split_object(msg)?;
    let (lead, name) = before.rsplit_once(' ')?;
    let mut lead = lead.trim_end();
    while let Some((rest, word)) = lead.rsplit_once(' ') {
        if !is_mark(word) {
            break;
        }
        lead = rest.trim_end();
    }
    if is_mark(lead) {
        lead = "";
    }
    Some((lead, name, vehicle))
}

/// The name in quotation marks in `rest`, the text after the player: an award's, as
/// every language writes it, unless the message ends with a target's vehicle (whose
/// name may have quotation marks).
fn quoted(rest: &str) -> Option<&str> {
    if split_object(rest).is_some() {
        return None;
    }
    let open = rest.find(['"', '“', '„', '«'])?;
    let inside = &rest[open + rest[open..].chars().next()?.len_utf8()..];
    let name = inside[..inside.rfind(['"', '”', '“', '»'])?].trim();
    (!name.is_empty()).then_some(name)
}

/// Whether `rest` ends as a sentence, so that it names no target.
fn is_sentence(rest: &str) -> bool {
    rest.ends_with(['.', '!', '。', '！'])
}

/// A vehicle name without leading marks (`▄P-63C` → `P-63C`).
fn vehicle_name(v: &str) -> String {
    v.trim()
        .trim_start_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '(' | '"' | '\''))
        .to_string()
}

/// Reads one cleaned message for `player`.
pub(super) fn classify(msg: &str, player: &str, phrases: &Phrases) -> Outcome {
    let mut out = Outcome::default();
    // The player acted: the message starts with their name and vehicle.
    let subject = split_subject(msg).filter(|(name, _, _)| name_matches(name, player));
    // Something was done to the player: the message ends with their name and vehicle.
    let target = split_target(msg).filter(|(_, name, _)| token_matches(name, player));
    let my_vehicle = match (subject, target) {
        (Some((_, v, _)), _) | (None, Some((_, _, v))) => v,
        (None, None) => return out,
    };
    out.vehicle = Some(vehicle_name(my_vehicle)).filter(|v| !v.is_empty());
    let me_subject = subject.is_some();
    let me_object = target.is_some();
    let verb = match (subject, target) {
        (Some((_, _, rest)), _) => match phrases.after_subject(rest) {
            None => quoted(rest).map(|award| (Verb::Achievement, Some(award.to_string()))),
            Some((Verb::Kill, _)) if target.is_none() && is_sentence(rest) => Some((Verb::Destroyed, None)),
            known => known,
        },
        (None, Some((lead, _, _))) => phrases.before_target(lead).map(|v| (v, None)),
        (None, None) => None,
    };
    let rest = subject.map_or("", |(_, _, rest)| rest);
    use HudEvent as H;
    out.events = match (me_subject, me_object, verb) {
        // Hurting yourself (own bombs, ramming).
        (true, true, Some((Verb::Kill, _))) => vec![H::Destroyed],
        (true, true, Some((Verb::Fire, _))) => vec![H::Fire, H::HitTaken(0.5)],
        (true, true, _) => vec![H::HitTaken(0.5)],
        (true, false, Some((Verb::Kill, _))) => vec![H::Kill],
        (true, false, Some((Verb::Fire | Verb::Critical | Verb::Severe, _))) => vec![H::Hit],
        (true, false, Some((Verb::Destroyed, _))) => vec![H::Destroyed],
        (true, false, Some((Verb::Achievement, award))) => {
            vec![H::Achievement(award.unwrap_or_default())]
        }
        (true, false, Some((Verb::FirstStrike, _))) => vec![H::Achievement("First strike".into())],
        (true, false, Some((Verb::Other, _))) => Vec::new(),
        (true, false, None) => {
            out.unknown_phrase = !rest.is_empty();
            Vec::new()
        }
        (false, _, Some((Verb::Kill, _))) => vec![H::Destroyed],
        (false, _, Some((Verb::Fire, _))) => vec![H::Fire, H::HitTaken(0.5)],
        (false, _, Some((Verb::Severe, _))) => vec![H::HitTaken(1.0)],
        // Critical hits, and phrases in languages or game versions not listed.
        (false, _, _) => vec![H::HitTaken(0.5)],
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use HudEvent as H;

    fn events(msg: &str, player: &str) -> Vec<HudEvent> {
        classify(&clean(msg), player, &Phrases::default()).events
    }

    #[test]
    fn cleaning_removes_zero_width_and_odd_spaces() {
        assert_eq!(clean("  A\u{a0}(Bf\u{200b} 109)\tshot   down\nB "), "A (Bf 109) shot down B");
        assert_eq!(clean("击\u{200b}落\u{200b}了"), "击落了");
        assert_eq!(clean(""), "");
    }

    #[test]
    fn subjects_and_objects_are_split_by_structure() {
        assert_eq!(
            split_subject("=ABCD= Moonhare (ITP (M-1)) critically damaged =EFGH= ⋇glimworm (Bf 110 G-4)"),
            Some(("=ABCD= Moonhare", "ITP (M-1)", "critically damaged =EFGH= ⋇glimworm (Bf 110 G-4)"))
        );
        assert_eq!(
            split_object("critically damaged =EFGH= ⋇glimworm (Bf 110 G-4)"),
            Some(("critically damaged =EFGH= ⋇glimworm", "Bf 110 G-4"))
        );
        assert_eq!(split_object("shot down X (ITP (M-1))"), Some(("shot down X", "ITP (M-1)")));
        assert_eq!(split_object("critically damaged Bf 110 G-4"), None, "AI targets have no vehicle");
        assert_eq!(split_subject("Brunhild has disconnected from the game."), None);
        assert_eq!(split_subject("Brunhildtd! kd?NET_PLAYER_DISCONNECT_FROM_GAME"), None);
        assert_eq!(split_subject("X (unclosed"), None);
        assert_eq!(split_subject(" (veh) has crashed."), None);
    }

    #[test]
    fn names_match_with_tags_marks_and_platform_suffixes() {
        assert!(name_matches("Kampfkeks77", "Kampfkeks77"));
        assert!(name_matches("[Nord] Kampfkeks77", "kampfkeks77"));
        assert!(name_matches("=EFGH= ⋇glimworm", "glimworm"));
        assert!(name_matches("*WDN* Pilot_Red7", "Pilot_Red7"));
        assert!(name_matches("^Reef^ CrispyBadger", "=Reef= CrispyBadger"), "a configured tag is ignored");
        assert!(name_matches("Pilot@psn", "Pilot"));
        assert!(name_matches("纸飞机爱好者", "纸飞机爱好者"));
        assert!(!name_matches("Kampfkeks779", "Kampfkeks77"));
        assert!(!name_matches("Kampfkeks", "Kampfkeks77"));
        assert!(!name_matches("Pilotx@psn", "Pilot"));
        assert!(!name_matches("anything", "  "));
    }

    #[test]
    fn english_kills_hits_and_deaths() {
        let me = "Kampfkeks77";
        assert_eq!(events("[Nord] Kampfkeks77 (F4U-4) shot down =NOPE= Someone (▄P-63C)", me), vec![H::Kill]);
        assert_eq!(events("Kampfkeks77 (Tiger E) destroyed Ivan (T-34-85)", me), vec![H::Kill]);
        assert_eq!(events("Kampfkeks77 (Tiger E) set afire Ivan (T-34-85)", me), vec![H::Hit]);
        assert_eq!(events("Kampfkeks77 (Tiger E) critically damaged Ivan (T-34-85)", me), vec![H::Hit]);
        assert_eq!(events("Kampfkeks77 (F4U-4) severely damaged Bf 110 G-4", me), vec![H::Hit]);
        assert_eq!(events("Kampfkeks77 (F4U-4) destroyed Pz.Kpfw. IV", me), vec![H::Kill], "AI targets count");
        assert_eq!(events("Ivan (T-34-85) destroyed Kampfkeks77 (Tiger E)", me), vec![H::Destroyed]);
        assert_eq!(events("Ivan (Yak-3) shot down =TAG= ⋇Kampfkeks77 (F4U-4)", me), vec![H::Destroyed]);
        assert_eq!(events("Ivan (T-34-85) set afire Kampfkeks77 (Tiger E)", me), vec![H::Fire, H::HitTaken(0.5)]);
        assert_eq!(events("Ivan (T-34-85) critically damaged Kampfkeks77 (Tiger E)", me), vec![H::HitTaken(0.5)]);
        assert_eq!(events("Ivan (T-34-85) severely damaged Kampfkeks77 (Tiger E)", me), vec![H::HitTaken(1.0)]);
        assert_eq!(events("Marlow (Yak-141) damaged Kampfkeks77 (BV 238)", me), vec![H::HitTaken(0.5)]);
        assert_eq!(events("Kampfkeks77 (F4U-4) has crashed.", me), vec![H::Destroyed]);
        assert_eq!(events("Kampfkeks77 (Tiger E) has been wrecked", me), vec![H::Destroyed]);
        assert_eq!(events("Kampfkeks77 (F4U-4) shot down by air defense.", me), vec![H::Destroyed]);
        assert_eq!(events("Kampfkeks77 (F4U-4) is ready for action.", me), vec![]);
    }

    #[test]
    fn other_players_messages_are_ignored() {
        let me = "Kampfkeks77";
        for msg in [
            "Ivan (T-34-85) destroyed Hans (Tiger E)",
            "Marlow (Yak-141) has crashed.",
            "Kampfkeks77x (F4U-4) shot down Ivan (Yak-3)",
            "GardenRake (I-185) critically damaged Bf 110 G-4",
            "Kampfkeks77 has disconnected from the game.",
            "Kampfkeks77td! kd?NET_PLAYER_DISCONNECT_FROM_GAME",
        ] {
            assert_eq!(events(msg, me), vec![], "{msg}");
        }
    }

    #[test]
    fn other_languages() {
        let me = "Pilot";
        // Kills, from the few words of each language that are known.
        assert_eq!(events("Pilot (Tiger E) zerstört Iwan (T-34-85)", me), vec![H::Kill]);
        assert_eq!(events("=DACH= Pilot (Bf 109 F-4) abgeschossen Spitfire_Pilot (Spitfire Mk Vb)", me), vec![H::Kill]);
        assert_eq!(events("Iwan (T-34-85) zerstört Pilot (Tiger E)", me), vec![H::Destroyed]);
        assert_eq!(events("Pilot (Spitfire) abattu Enemy (Bf 109)", me), vec![H::Kill]);
        assert_eq!(events("Pilot (Т-34) уничтожил Enemy (Tiger E)", me), vec![H::Kill]);
        assert_eq!(events("Enemy (Tiger E) нанёс фатальное повреждение Pilot (Т-34)", me), vec![H::HitTaken(1.0)]);
        // Chinese, as the game writes it (with zero-width spaces between characters).
        assert_eq!(events("Pilot (歼-7) 击\u{200b}落\u{200b}了 Enemy (F-5E)", me), vec![H::Kill]);
        assert_eq!(events("Pilot (歼-7) 已\u{200b}坠\u{200b}毁。", me), vec![H::Destroyed]);
        // Japanese, with the line-break marks as spaces or not.
        assert_eq!(events("Pilot (零戦) は墜落しました", me), vec![H::Destroyed]);
        assert_eq!(events("Pilot (零戦) は\t墜落しました", me), vec![H::Destroyed]);
        // Damage in words that aren't known is still damage.
        assert_eq!(events("Iwan (T-34-85) beschossen Pilot (Tiger E)", me), vec![H::HitTaken(0.5)]);
    }

    #[test]
    fn a_kill_phrase_that_names_no_target_is_the_players_own_loss() {
        for msg in ["Pilot (Bf 109 F-4) Abgeschossen durch die Flak.", "Pilot (Spitfire) abattu par la flak !", "Pilot (F-86) shot down by air defense."] {
            assert_eq!(events(msg, "Pilot"), vec![H::Destroyed], "{msg}");
        }
        assert_eq!(events("Pilot (F4U-4) destroyed Pz.Kpfw. IV", "Pilot"), vec![H::Kill], "an AI target");
        assert_eq!(events("Pilot (F4U-4) destroyed Ace. (T-34 M.)", "Pilot"), vec![H::Kill]);
    }

    #[test]
    fn an_award_is_known_by_its_quotation_marks() {
        for (msg, award) in [
            ("Pilot (Tiger E) hat \"Rächer\" bekommen", "Rächer"),
            ("Pilot (Spitfire) a gagné « Vengeur »", "Vengeur"),
            ("Pilot (IAR 80) are acum „Răzbunător”", "Răzbunător"),
            ("Pilot (Ki-84 ko) \"プロフェッショナル: x2\" を\t達成", "プロフェッショナル: x2"),
            ("Pilot (歼-7) “专家”", "专家"),
        ] {
            assert_eq!(events(msg, "Pilot"), vec![H::Achievement(award.into())], "{msg}");
        }
        // A target's vehicle may have a name in quotation marks.
        assert_eq!(events("Pilot (Tiger E) xyzzied Enemy (M4 \"Calliope\")", "Pilot"), vec![]);
        assert_eq!(events("Other (Tiger E) hat \"Rächer\" bekommen", "Pilot"), vec![]);
    }

    #[test]
    fn ai_attackers_have_no_name_or_vehicle() {
        let me = "Kampfwurst";
        // AI units appear as the bare unit name or as `(unit)`.
        assert_eq!(events("ZSU-23-4V destroyed =DACH= Kampfwurst (Tiger E)", me), vec![H::Destroyed]);
        assert_eq!(events("(ZSU-23-4V) destroyed Kampfwurst (Tiger E)", me), vec![H::Destroyed]);
        assert_eq!(
            events("Pz.Kpfw. IV Ausf. H set afire Kampfwurst (M4A3 (76) W)", me),
            vec![H::Fire, H::HitTaken(0.5)]
        );
        assert_eq!(events("B-17G severely damaged ⋇Kampfwurst (Bf 109 G-6)", me), vec![H::HitTaken(1.0)]);
        assert_eq!(events("Flak 38 shot down Kampfwurst (Fw 190 A-5)", me), vec![H::Destroyed]);
        assert_eq!(
            classify("ZSU-23-4V destroyed Kampfwurst (M4A3 (76) W)", me, &Phrases::default()).vehicle.as_deref(),
            Some("M4A3 (76) W")
        );
        assert_eq!(events("Enemy (T-34) xyzzied Kampfwurst (Tiger E)", me), vec![H::HitTaken(0.5)]);
    }

    #[test]
    fn lines_from_live_captures() {
        // A tank test drive (English client): an AI target has no vehicle.
        assert_eq!(events("PlayerOne (Fox) destroyed ZSU-23-4V", "PlayerOne"), vec![H::Kill]);
        // An air battle: `*` before a name.
        let fire = "tamborito9 (Spitfire) set afire *kiri_ao (Spitfire)";
        assert_eq!(events(fire, "tamborito9"), vec![H::Hit]);
        assert_eq!(events(fire, "kiri_ao"), vec![H::Fire, H::HitTaken(0.5)]);
        assert_eq!(events(fire, "someone_else"), vec![]);
        assert_eq!(events("*kiri_ao (Spitfire) has crashed.", "kiri_ao"), vec![H::Destroyed]);
        // The Chinese client: a `^TAG^` squadron tag, zero-width spaces between
        // characters, AI targets named `AI…`.
        let me = "TeapotEngineer";
        assert_eq!(events("^JKLM^ TeapotEngineer (F-4J) 击\u{200b}毁\u{200b}了 AI米\u{200b}格-15bis", me), vec![H::Kill]);
        assert_eq!(events("^JKLM^ TeapotEngineer (F-4J) 已\u{200b}坠\u{200b}毁。", me), vec![H::Destroyed]);
        // Parts joined with no-break spaces, as the game builds them.
        assert_eq!(
            events("=DACH=\u{a0}Kampfwurst\u{a0}(Tiger\u{a0}E) destroyed Volkov_T\u{a0}(T-34-85)", "Kampfwurst"),
            vec![H::Kill]
        );
    }

    #[test]
    fn only_the_players_own_kills_count() {
        let me = "Kampfwurst";
        for msg in [
            "Kampfwurst2 (Tiger E) destroyed Volkov_T (T-34-85)",
            "xKampfwurst (Tiger E) destroyed Volkov_T (T-34-85)",
            "Volkov_T (T-34-85) destroyed Kampfwurst2 (Tiger E)",
            "=DACH= Teammate (Panther D) destroyed Volkov_T (T-34-85)",
            "Volkov_T (T-34-85) destroyed =DACH= Teammate (Panther D)",
            "ZSU-23-4V destroyed Teammate (Panther D)",
            "Teammate (Panther D) has achieved \"Avenger\"",
        ] {
            assert_eq!(events(msg, me), vec![], "{msg}");
        }
        // A platform suffix in the setting is ignored, as the game cuts it.
        assert_eq!(events("⋇Kampfwurst (F-4J) shot down Ivan (MiG-21)", "Kampfwurst@psn"), vec![H::Kill]);
    }

    #[test]
    fn unknown_phrases_still_count_as_hits_taken() {
        // A made-up language: the structure alone says the player was the target.
        assert_eq!(events("Enemy (T-34) xyzzied Pilot (Tiger E)", "Pilot"), vec![H::HitTaken(0.5)]);
        // The player doing something unknown cannot be guessed; it is flagged.
        let out = classify("Pilot (Tiger E) xyzzied Enemy (T-34)", "Pilot", &Phrases::default());
        assert!(out.events.is_empty());
        assert!(out.unknown_phrase);
    }

    #[test]
    fn achievements_carry_the_award_name() {
        assert_eq!(
            events("⋇Jace36647 (F-4S) has achieved \"Fighter Rescuer\"", "Jace36647"),
            vec![H::Achievement("Fighter Rescuer".into())]
        );
        assert_eq!(
            events("Pilot (F-4J) has achieved \"Double strike!\"", "pilot"),
            vec![H::Achievement("Double strike!".into())]
        );
        assert_eq!(events("Pilot (F/A-18A) has delivered the first strike!", "Pilot"), vec![H::Achievement("First strike".into())]);
    }

    #[test]
    fn self_inflicted_damage() {
        assert_eq!(events("Pilot (Il-2) destroyed Pilot (Il-2)", "Pilot"), vec![H::Destroyed]);
        assert_eq!(events("Pilot (Il-2) critically damaged Pilot (Il-2)", "Pilot"), vec![H::HitTaken(0.5)]);
    }

    #[test]
    fn the_players_vehicle_is_reported() {
        let built_in = Phrases::default();
        assert_eq!(classify("Pilot (▄P-63C) shot down X (Yak-3)", "Pilot", &built_in).vehicle.as_deref(), Some("P-63C"));
        assert_eq!(classify("X (Yak-3) shot down Pilot (ITP (M-1))", "Pilot", &built_in).vehicle.as_deref(), Some("ITP (M-1)"));
        assert_eq!(classify("X (Yak-3) shot down Y (P-63C)", "Pilot", &built_in).vehicle, None);
    }
}
