/// Why talking to the device failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// No answer in time.
    TimedOut,
    /// Candela didn't send it: it isn't on the list in `maker.json`, it is too slow for a
    /// fan, or the device stored too much already.
    Refused,
    /// The device or the system said no.
    Failed,
    /// The device is gone.
    Gone,
    /// The call itself was wrong.
    Wrong,
}

/// What went wrong, with a sentence for people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: Kind,
    /// Shown to the user; empty if nobody said anything ([`Say`]).
    pub said: String,
}

pub type Result<T = ()> = core::result::Result<T, Error>;

impl Error {
    /// Something that went wrong in the module's own eyes.
    pub fn new(said: impl Into<String>) -> Self {
        Self { kind: Kind::Failed, said: said.into() }
    }
}

impl From<Kind> for Error {
    fn from(kind: Kind) -> Self {
        Self { kind, said: String::new() }
    }
}

/// Adds a sentence for people to an error: `hid::output(&report).say("The hub didn't take
/// the colours")?`.
pub trait Say<T> {
    fn say(self, sentence: &str) -> Result<T>;
}

impl<T> Say<T> for Result<T> {
    fn say(self, sentence: &str) -> Result<T> {
        self.map_err(|e| Error { said: sentence.to_string(), ..e })
    }
}

/// The number Candela gives for an error, or how many bytes went through.
pub(crate) fn read(n: i32) -> Result<usize> {
    match n {
        0.. => Ok(n as usize),
        -1 => Err(Kind::TimedOut.into()),
        -2 => Err(Kind::Refused.into()),
        -3 => Err(Kind::Failed.into()),
        -4 => Err(Kind::Gone.into()),
        _ => Err(Kind::Wrong.into()),
    }
}
