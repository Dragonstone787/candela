//! The echo rules (section 8.5 of docs/protocols/windows-audio-mixes.md):
//!
//! - Candela never captures itself: its own programs can't be a channel, and its
//!   own process is never a capture's target.
//! - A program that records the microphone (Discord, OBS, Teams, a browser in a
//!   call) never goes into that microphone's stream mix: call partners would hear
//!   their own voices come back. It can't be added while it records, and a
//!   channel whose program starts recording later is held out of the mix until it
//!   stops.
//! - A whole output as a channel carries everything that plays there. While a
//!   program that records the microphone has sound open on that output (the
//!   headphones during a call), the channel is held out of the mix for the same
//!   reason: the call's voices would go back to the call.
//! - The microphone the stream mix goes out of can't be one of its own channels:
//!   it would record itself, mix included.
//! - Into a virtual cable: neither end of the cable can be a channel (the mix
//!   would play into itself), and a program that records the cable's other end
//!   stays out of the mix, as one recording the microphone does.

/// Candela's own program files, lower case: the service (with and without a
/// console window) and the tray app.
pub const OWN_PROGRAMS: [&str; 3] = ["candela.exe", "candelaw.exe", "candela-app.exe"];

/// Why a channel can't be in the stream mix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It is Candela itself.
    Candela,
    /// The program records the microphone the stream mix goes out of.
    RecordsMicrophone,
    /// It is that microphone.
    TheMicrophone,
    /// It is an end of the virtual cable the stream mix is played into.
    TheCable,
}

impl Refusal {
    /// A word for the API.
    pub fn word(self) -> &'static str {
        match self {
            Refusal::Candela => "candela",
            Refusal::RecordsMicrophone => "records_microphone",
            Refusal::TheMicrophone => "the_microphone",
            Refusal::TheCable => "the_cable",
        }
    }

    /// What the user reads, about the program or device `name` and the
    /// microphone `mic`.
    pub fn message(self, name: &str, mic: &str) -> String {
        match self {
            Refusal::Candela => "Candela can't be a channel of its own mix".to_string(),
            Refusal::RecordsMicrophone => format!(
                "{name} records {mic}, so it stays out of the stream mix: everyone it sends your \
                 voice to would hear themselves back"
            ),
            Refusal::TheMicrophone => {
                format!("{mic} is the microphone the stream mix goes out of; it can't be a channel too")
            }
            Refusal::TheCable => {
                format!("{name} is the virtual cable the stream mix goes into; it can't be a channel too")
            }
        }
    }
}

/// Whether program `exe` may be in the stream mix while `recorders` (program
/// files, any case) record the microphone.
pub fn check_program(exe: &str, recorders: &[String]) -> Result<(), Refusal> {
    let exe = exe.to_lowercase();
    let file = exe.rsplit(['\\', '/']).next().unwrap_or(&exe);
    if OWN_PROGRAMS.contains(&file) {
        return Err(Refusal::Candela);
    }
    if recorders.iter().any(|r| r.eq_ignore_ascii_case(file)) {
        return Err(Refusal::RecordsMicrophone);
    }
    Ok(())
}

/// The first of `playing` (the program files with sound open on an output, any
/// case, "" unknown) that records the microphone: while there is one, that
/// output stays out of the stream mix.
pub fn recorder_on_output<'a>(playing: &[&'a str], recorders: &[String]) -> Option<&'a str> {
    playing.iter().copied().find(|exe| !exe.is_empty() && check_program(exe, recorders) == Err(Refusal::RecordsMicrophone))
}

/// What the user reads about output `output` held out of the stream mix
/// because `program` plays on it and records microphone `mic`.
pub fn output_message(output: &str, program: &str, mic: &str) -> String {
    format!(
        "{program} plays on {output} and records {mic}, so {output} stays out of the stream mix: everyone \
         {program} sends your voice to would hear themselves back"
    )
}

/// Whether input device `id` may be a channel of the stream mix out of
/// microphone `mic`.
pub fn check_input(id: &str, mic: &str) -> Result<(), Refusal> {
    if !mic.is_empty() && id.eq_ignore_ascii_case(mic) { Err(Refusal::TheMicrophone) } else { Ok(()) }
}

/// Whether device `id` (an output or an input) may be a channel while the
/// stream mix is played into `cable`: neither of its ends can.
pub fn check_cable(id: &str, cable: Option<&super::CableChoice>) -> Result<(), Refusal> {
    match cable {
        Some(c) if [&c.playback, &c.recording].iter().any(|e| !e.is_empty() && e.eq_ignore_ascii_case(id)) => {
            Err(Refusal::TheCable)
        }
        _ => Ok(()),
    }
}

/// Whether process `pid` may be a capture's target: never Candela's own.
pub fn may_capture(pid: u32) -> bool {
    pid != std::process::id() && pid != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_that_record_the_microphone_stay_out() {
        let recorders = vec!["Discord.exe".to_string(), "obs64.exe".to_string()];
        assert_eq!(check_program("discord.exe", &recorders), Err(Refusal::RecordsMicrophone));
        assert_eq!(check_program("OBS64.EXE", &recorders), Err(Refusal::RecordsMicrophone));
        assert_eq!(check_program("spotify.exe", &recorders), Ok(()));
        assert_eq!(check_program("spotify.exe", &[]), Ok(()));
        assert!(Refusal::RecordsMicrophone.message("Discord", "Microphone (Wave:3)").contains("Discord records Microphone (Wave:3)"));
    }

    #[test]
    fn an_output_a_recorder_plays_on_stays_out() {
        let recorders = vec!["Discord.exe".to_string()];
        assert_eq!(recorder_on_output(&["spotify.exe", "discord.exe"], &recorders), Some("discord.exe"));
        assert_eq!(recorder_on_output(&["spotify.exe", "", "candela.exe"], &recorders), None);
        assert_eq!(recorder_on_output(&["discord.exe"], &[]), None, "it plays there but doesn't record");
        assert_eq!(recorder_on_output(&[], &recorders), None);
        let why = output_message("Headphones", "discord.exe", "Microphone (Wave:3)");
        assert!(why.contains("discord.exe plays on Headphones and records Microphone (Wave:3)"), "{why}");
    }

    #[test]
    fn candela_never_captures_itself() {
        for own in ["candela.exe", "CandelaW.exe", "candela-app.exe", r"C:\Program Files\Candela\candela.exe"] {
            assert_eq!(check_program(own, &[]), Err(Refusal::Candela), "{own}");
        }
        assert!(!may_capture(std::process::id()));
        assert!(!may_capture(0));
        assert!(may_capture(std::process::id().wrapping_add(1).max(1)));
    }

    #[test]
    fn the_microphone_isnt_its_own_channel() {
        assert_eq!(check_input("{0.0.1.00000000}.{abc}", "{0.0.1.00000000}.{ABC}"), Err(Refusal::TheMicrophone));
        assert_eq!(check_input("{0.0.1.00000000}.{def}", "{0.0.1.00000000}.{abc}"), Ok(()));
        assert_eq!(check_input("anything", ""), Ok(()));
    }

    #[test]
    fn the_cable_isnt_its_own_channel() {
        let cable = super::super::CableChoice { playback: "out".into(), recording: "in".into(), ..Default::default() };
        assert_eq!(check_cable("OUT", Some(&cable)), Err(Refusal::TheCable));
        assert_eq!(check_cable("in", Some(&cable)), Err(Refusal::TheCable));
        assert_eq!(check_cable("speakers", Some(&cable)), Ok(()));
        assert_eq!(check_cable("out", None), Ok(()));
        assert!(Refusal::TheCable.message("CABLE Input", "x").starts_with("CABLE Input is the virtual cable"));
    }
}
