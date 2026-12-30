//! Messages on Corsair's pipes: a length (four bytes, little endian), then text with a
//! zero byte after it, which the length counts.

use candela_core::Rgb;

/// Longest message taken, and the longest sent.
pub const MAX_MESSAGE: usize = 65_535;
/// Bytes of the length before each message.
pub const LENGTH: usize = 4;
/// Most LEDs in one list.
pub const MAX_LEDS: usize = 4096;

/// A message longer than [`MAX_MESSAGE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong(pub u32);

impl std::fmt::Display for TooLong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a message of {} bytes (at most {MAX_MESSAGE})", self.0)
    }
}

impl std::error::Error for TooLong {}

/// How many bytes follow a length. 0 is an empty message, to skip.
pub fn body_len(length: [u8; LENGTH]) -> Result<usize, TooLong> {
    let n = u32::from_le_bytes(length);
    match usize::try_from(n) {
        Ok(len) if len <= MAX_MESSAGE => Ok(len),
        _ => Err(TooLong(n)),
    }
}

/// The text of a message, with or without its zero byte. Bytes that aren't UTF-8 are
/// replaced: the request they belong to still gets its reply.
pub fn text(body: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(body.strip_suffix(&[0]).unwrap_or(body))
}

/// A whole message.
pub fn encode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(LENGTH + text.len() + 1);
    out.extend_from_slice(&(text.len() as u32 + 1).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    out.push(0);
    out
}

/// The process id in a game's greeting (`:pid:4321`).
pub fn greeting(text: &str) -> Option<u32> {
    let pid = text.trim().strip_prefix(":pid:")?;
    pid.parse().ok().filter(|pid| *pid != 0)
}

/// A list of colours, `1,255,0,0#2,0,255,0`: LED id, red, green, blue. Channels outside
/// 0 to 255 are clamped. `None` for anything else, or too many LEDs.
pub fn read_colors(list: &str) -> Option<Vec<(i64, Rgb)>> {
    let mut out = Vec::new();
    for entry in list.split('#').map(str::trim).filter(|e| !e.is_empty()) {
        let mut numbers = entry.split(',').map(|n| n.trim().parse::<i64>().ok());
        let mut next = || numbers.next().flatten();
        let (id, r, g, b) = (next()?, next()?, next()?, next()?);
        if numbers.next().is_some() || out.len() == MAX_LEDS {
            return None;
        }
        let [r, g, b] = [r, g, b].map(|c| c.clamp(0, 255) as u8);
        out.push((id, Rgb::new(r, g, b)));
    }
    Some(out)
}

/// The text of a list of colours.
pub fn write_colors(colors: impl IntoIterator<Item = (i64, Rgb)>) -> String {
    let entries: Vec<String> = colors.into_iter().map(|(id, c)| format!("{id},{},{},{}", c.r, c.g, c.b)).collect();
    entries.join("#")
}
