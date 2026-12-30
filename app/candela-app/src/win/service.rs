//! The service's processes: finding them, starting the service without a console
//! window, and waiting for it to end.

use crate::log::log;
use crate::words::{Why, messages};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

/// The service.
pub const SERVICE_EXE: &str = "candela.exe";
/// Starts the service without a console window (what the login task runs too).
pub const LAUNCHER_EXE: &str = "candelaw.exe";

/// `CREATE_NO_WINDOW`: a console program started with it gets no console window.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// `CREATE_NEW_PROCESS_GROUP`.
pub const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// The folder this app runs from, which also holds `candela.exe`.
pub fn program_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(Path::to_path_buf)
}

/// All processes as (process id, program file name).
pub fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    // SAFETY: a process snapshot walked with a correctly sized entry, then closed.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snapshot, &mut entry).is_ok();
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            out.push((
                entry.th32ProcessID,
                String::from_utf16_lossy(&entry.szExeFile[..len]),
            ));
            ok = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

/// Whether a `candela.exe` runs (answering or not: it may be starting up, or
/// shutting down and handing devices back).
pub fn service_process_running() -> bool {
    processes()
        .iter()
        .any(|(_, name)| name.eq_ignore_ascii_case(SERVICE_EXE))
}

/// Whether process `pid` still runs as `candela.exe`.
pub fn service_pid_alive(pid: u32) -> bool {
    processes()
        .iter()
        .any(|(p, name)| *p == pid && name.eq_ignore_ascii_case(SERVICE_EXE))
}

/// The process listening on `addr` (or on the wildcard address with its port).
pub fn listener_pid(addr: SocketAddr) -> Option<u32> {
    let family = if addr.is_ipv4() {
        AF_INET.0
    } else {
        AF_INET6.0
    };
    let mut size = 0u32;
    // SAFETY: a size query, then a read into a buffer of at least that size; rows
    // are read within the count the table states.
    unsafe {
        let _ = GetExtendedTcpTable(
            None,
            &mut size,
            false,
            family as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if size == 0 {
            return None;
        }
        // A u32 buffer keeps the table aligned; spare room in case it grew.
        let mut buf = vec![0u32; (size as usize).div_ceil(4) + 64];
        size = (buf.len() * 4) as u32;
        let status = GetExtendedTcpTable(
            Some(buf.as_mut_ptr().cast()),
            &mut size,
            false,
            family as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if status != NO_ERROR.0 {
            return None;
        }
        let count = buf[0] as usize;
        let row_size = if addr.is_ipv4() {
            size_of::<MIB_TCPROW_OWNER_PID>()
        } else {
            size_of::<MIB_TCP6ROW_OWNER_PID>()
        };
        if 4 + count * row_size > buf.len() * 4 {
            return None;
        }
        let base = buf.as_ptr().cast::<u8>().add(4);
        let port_of = |dw: u32| u16::from_be(dw as u16);
        let matches = |ip: IpAddr| ip == addr.ip() || ip.is_unspecified();
        if addr.is_ipv4() {
            let rows = std::slice::from_raw_parts(base.cast::<MIB_TCPROW_OWNER_PID>(), count);
            rows.iter()
                .find(|r| {
                    port_of(r.dwLocalPort) == addr.port()
                        && matches(IpAddr::V4(Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes())))
                })
                .map(|r| r.dwOwningPid)
        } else {
            let rows = std::slice::from_raw_parts(base.cast::<MIB_TCP6ROW_OWNER_PID>(), count);
            rows.iter()
                .find(|r| {
                    port_of(r.dwLocalPort) == addr.port()
                        && matches(IpAddr::V6(Ipv6Addr::from(r.ucLocalAddr)))
                })
                .map(|r| r.dwOwningPid)
        }
    }
}

/// Waits until the service process `pid` (or, unknown, every `candela.exe`) has
/// ended. False on timeout.
pub fn wait_for_exit(pid: Option<u32>, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let running = match pid {
            Some(pid) => service_pid_alive(pid),
            None => service_process_running(),
        };
        if !running {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Starts `candelaw.exe --background` from `dir`: the service without a console
/// window and without administrator rights.
pub fn spawn_launcher(dir: &Path) -> Result<(), Why> {
    use std::os::windows::process::CommandExt;
    let launcher = dir.join(LAUNCHER_EXE);
    if !launcher.is_file() {
        let folder = dir.display().to_string();
        return Err(Why::new(&messages::PROGRAM_MISSING, &[("program", LAUNCHER_EXE), ("folder", &folder)]));
    }
    std::process::Command::new(&launcher)
        .arg("--background")
        .current_dir(dir)
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(drop)
        .map_err(|e| messages::program_failed(&launcher, &e.to_string()))
}

/// Starts the service: through the login task when there is one (it runs with
/// administrator rights, which RAM lighting needs, and starting it asks nothing),
/// else with `candelaw.exe`. `started` is asked whether the task's start took.
pub fn start(dir: &Path, mut started: impl FnMut(Duration) -> bool) -> Result<(), Why> {
    if super::autostart::task_state().is_some() {
        match super::autostart::run_task() {
            Ok(()) => {
                if started(Duration::from_secs(10)) {
                    return Ok(());
                }
                log!("the login task did not start the service; starting candelaw.exe instead");
            }
            Err(e) => log!("cannot run the login task: {e}"),
        }
    }
    spawn_launcher(dir)
}
