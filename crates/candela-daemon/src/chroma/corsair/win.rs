//! Windows' named pipes for the server, and what it asks Windows.
//!
//! Corsair's library 3.0.464 accepts pipes with this access list, made with administrator
//! rights or without, from games with them or without.

use super::server::{Direction, Pipe, Transport};
use candela_games::corsair::KeyboardLayout;
use std::io;
use std::os::windows::io::AsRawHandle;
use tokio::net::windows::named_pipe::{NamedPipeServer, PipeMode, ServerOptions};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Pipes::GetNamedPipeClientProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, MAPVK_VK_TO_VSC, MapVirtualKeyExW};
use windows::core::HSTRING;

/// iCUE's program, which has these pipes while it runs. Unverified: which of its
/// services keep them when its window is closed (their names being taken says so too).
const ICUE: &str = "iCUE.exe";
/// Room for messages in each direction.
const BUFFER: u32 = 65_536;

pub(super) struct Pipes;

impl Transport for Pipes {
    type Pipe = NamedPipeServer;

    fn listen(&self, name: &str, direction: Direction, first: bool) -> io::Result<NamedPipeServer> {
        let access = Access::new()?;
        let mut attributes = access.attributes();
        let from_game = direction == Direction::FromGame;
        let mut options = ServerOptions::new();
        options
            .pipe_mode(PipeMode::Byte)
            .access_inbound(from_game)
            .access_outbound(!from_game)
            .reject_remote_clients(true)
            .first_pipe_instance(first)
            .in_buffer_size(BUFFER)
            .out_buffer_size(BUFFER);
        // SAFETY: a valid SECURITY_ATTRIBUTES whose descriptor lives past the call.
        let made = unsafe { options.create_with_security_attributes_raw(name, (&raw mut attributes).cast()) };
        // What Windows says to a first instance that isn't, or to one too many.
        let taken = [ERROR_ACCESS_DENIED.0, ERROR_PIPE_BUSY.0].map(|code| Some(code as i32));
        made.map_err(|e| {
            if first && taken.contains(&e.raw_os_error()) { io::Error::new(io::ErrorKind::AddrInUse, e) } else { e }
        })
    }

    fn program(&self, pid: u32) -> Option<String> {
        candela_osd::processes::name_of(pid)
    }

    fn icue_runs(&self) -> bool {
        candela_osd::processes::list().is_some_and(|l| l.values().any(|name| name.eq_ignore_ascii_case(ICUE)))
    }

    fn keyboard(&self) -> KeyboardLayout {
        // SAFETY: queries without pointers: this thread's layout, which is the one the
        // user had when the service started, and its keys.
        unsafe {
            let layout = GetKeyboardLayout(0);
            // The low word is the language.
            let mut keyboard = KeyboardLayout::of_language(layout.0 as usize as u16);
            for letter in 'A'..='Z' {
                keyboard.set_letter(letter, MapVirtualKeyExW(letter as u32, MAPVK_VK_TO_VSC, Some(layout)));
            }
            keyboard
        }
    }
}

impl Pipe for NamedPipeServer {
    async fn opened(&self) -> io::Result<()> {
        self.connect().await
    }

    fn client(&self) -> Option<u32> {
        let mut pid = 0;
        // SAFETY: an open pipe of ours, and a local to fill in. This asks the pipe and
        // opens no process.
        unsafe { GetNamedPipeClientProcessId(HANDLE(self.as_raw_handle()), &mut pid) }.ok()?;
        (pid != 0).then_some(pid)
    }
}

/// Who may open the pipes, as SDDL. Without one, pipes of a service with administrator
/// rights let only administrators write.
///
/// - Nobody over the network (`NU`), whatever else they are; `reject_remote_clients`
///   says so too.
/// - This account reads and writes, with administrator rights or not: the games of the
///   user the service runs for. Without knowing the account, whoever is signed in at
///   this PC (`IU`). Writing includes making another instance of the pipe, which can't
///   be left out: Windows counts it in the general right to write that a program asks
///   for when it opens a pipe.
/// - The label (`ML`) lets programs of ordinary (medium) integrity write, not only those
///   with administrator rights.
fn access_list(account: Option<&str>) -> String {
    let who = account.unwrap_or("IU");
    format!("D:P(D;;GA;;;NU)(A;;GRGW;;;{who})S:(ML;;NW;;;ME)")
}

/// The security descriptor of a pipe, freed when dropped.
struct Access(PSECURITY_DESCRIPTOR);

impl Access {
    fn new() -> io::Result<Self> {
        let list = access_list(crate::elevation::account_sid().as_deref());
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: SDDL text in, a descriptor Windows allocates out (freed in Drop).
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(list),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }
        .map_err(io::Error::from)?;
        Ok(Self(descriptor))
    }

    /// Attributes that give a new pipe this descriptor (valid while it lives).
    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }
}

impl Drop for Access {
    fn drop(&mut self) {
        // SAFETY: memory ConvertStringSecurityDescriptorToSecurityDescriptorW allocated.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0.0)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::windows::named_pipe::ClientOptions;

    /// Real pipes with the real access list, opened as a game does: one way each, by
    /// this very process. Fails from a network logon (ssh), which the list shuts out.
    #[tokio::test]
    async fn pipes_carry_one_way_and_know_their_client() {
        let name = |way: &str| format!(r"\\.\pipe\CandelaTest\{}{way}", std::process::id());
        let input = Pipes.listen(&name("_in"), Direction::FromGame, true).unwrap();
        let mut output = Pipes.listen(&name("_out"), Direction::ToGame, true).unwrap();
        let taken = Pipes.listen(&name("_in"), Direction::FromGame, true).unwrap_err();
        assert_eq!(taken.kind(), io::ErrorKind::AddrInUse);
        let mut to = ClientOptions::new().read(false).open(name("_in")).unwrap();
        let mut from = ClientOptions::new().write(false).open(name("_out")).unwrap();
        for pipe in [&input, &output] {
            pipe.opened().await.unwrap();
            assert_eq!(pipe.client(), Some(std::process::id()));
        }
        to.write_all(b"hello").await.unwrap();
        let mut input = input;
        let mut got = [0; 5];
        input.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, b"hello");
        // What was written stays readable though the server closes its end.
        output.write_all(b"there").await.unwrap();
        drop(output);
        from.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, b"there");
        // The game is gone.
        drop(to);
        assert!(input.read(&mut got).await.map_or(true, |n| n == 0));
    }
}
