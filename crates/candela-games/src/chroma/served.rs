//! What the sources with web servers of their own share ([`crate::gamesense`],
//! [`crate::aura`]): the service has the sockets, the sources answer the requests.

/// Whose request it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sender {
    pub pid: Option<u32>,
    /// The program's file name (may be empty).
    pub exe: String,
}

/// What a request is answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// The HTTP status.
    pub status: u16,
    /// JSON.
    pub body: String,
}
