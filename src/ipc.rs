//! Unix domain socket IPC client and on-demand launcher for `mozc_server`.

use crate::wire::{InputCommandType, MozcInput, MozcOutput};
use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const DEFAULT_SERVER_PATH: &str = "/usr/lib/mozc/mozc_server";
const IPC_TIMEOUT: Duration = Duration::from_millis(300);
const RETRY_BACKOFF: Duration = Duration::from_secs(3);
const MAX_RESPONSE_BYTES: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
enum SocketEndpoint {
    Abstract(String),
    Path(PathBuf),
}

impl SocketEndpoint {
    fn connect(&self) -> io::Result<UnixStream> {
        match self {
            Self::Abstract(name) => {
                let addr = SocketAddr::from_abstract_name(name.as_bytes())?;
                UnixStream::connect_addr(&addr)
            }
            Self::Path(path) => UnixStream::connect(path),
        }
    }
}

pub struct MozcClient {
    server_path: String,
    endpoint: Option<SocketEndpoint>,
    retry_after: Option<Instant>,
}

impl MozcClient {
    pub fn new(server_path: String) -> Self {
        let endpoint = discover_reachable_endpoint();
        Self {
            server_path,
            endpoint,
            retry_after: None,
        }
    }

    pub fn set_server_path(&mut self, server_path: String) {
        if self.server_path != server_path {
            self.server_path = server_path;
            self.retry_after = None;
        }
    }

    /// True if a `mozc_server` socket is reachable or the configured server binary exists.
    pub fn is_available(&mut self) -> bool {
        if self.can_connect() {
            return true;
        }
        if let Some(ep) = discover_reachable_endpoint() {
            self.endpoint = Some(ep);
            return true;
        }
        Path::new(&self.server_path).is_file()
    }

    pub fn create_session(&mut self) -> Option<u64> {
        if let Some(deadline) = self.retry_after
            && Instant::now() < deadline
        {
            return None;
        }
        if !self.ensure_connection() {
            self.retry_after = Some(Instant::now() + RETRY_BACKOFF);
            return None;
        }
        let input = MozcInput {
            command_type: InputCommandType::CreateSession,
            id: None,
            key: None,
            command: None,
            delete_preceding_text: true,
            process_id: Some(std::process::id()),
        };
        match self.call(&input) {
            Ok(resp) if resp.error_code == 0 && resp.id.unwrap_or(0) != 0 => {
                self.retry_after = None;
                resp.id
            }
            _ => {
                self.retry_after = Some(Instant::now() + RETRY_BACKOFF);
                None
            }
        }
    }

    pub fn delete_session(&mut self, session_id: u64) {
        let input = MozcInput {
            command_type: InputCommandType::DeleteSession,
            id: Some(session_id),
            key: None,
            command: None,
            delete_preceding_text: false,
            process_id: None,
        };
        let _ = self.call(&input);
    }

    pub fn call(&mut self, request: &MozcInput) -> io::Result<MozcOutput> {
        let mut stream = match self.endpoint.as_ref().map(SocketEndpoint::connect) {
            Some(Ok(stream)) => stream,
            _ => {
                // Server may have restarted on a new abstract socket name.
                if let Some(ep) = discover_reachable_endpoint() {
                    let s = ep.connect()?;
                    self.endpoint = Some(ep);
                    s
                } else {
                    return Err(io::Error::new(
                        io::ErrorKind::NotConnected,
                        "mozc_server socket unreachable",
                    ));
                }
            }
        };
        stream.set_write_timeout(Some(IPC_TIMEOUT))?;
        stream.set_read_timeout(Some(IPC_TIMEOUT))?;

        let payload = request.encode();
        stream.write_all(&payload)?;
        stream.shutdown(Shutdown::Write)?;

        let mut resp_bytes = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf)?;
            if n == 0 {
                break;
            }
            resp_bytes.extend_from_slice(&buf[..n]);
            if resp_bytes.len() > MAX_RESPONSE_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "mozc response exceeds 1 MiB",
                ));
            }
        }
        if resp_bytes.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "empty mozc response",
            ));
        }
        MozcOutput::decode(&resp_bytes)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))
    }

    fn can_connect(&self) -> bool {
        self.endpoint
            .as_ref()
            .is_some_and(|ep| ep.connect().is_ok())
    }

    fn ensure_connection(&mut self) -> bool {
        if self.can_connect() {
            return true;
        }
        if let Some(ep) = discover_reachable_endpoint() {
            self.endpoint = Some(ep);
            return true;
        }
        if !launch_server(&self.server_path) {
            return false;
        }
        // Poll briefly for mozc_server to bind its abstract/file socket.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Some(ep) = discover_reachable_endpoint() {
                self.endpoint = Some(ep);
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

/// Launch `mozc_server` in its own session (`setsid`) and reap it off-thread
/// if it ever exits so no zombie process is left behind.
fn launch_server(server_path: &str) -> bool {
    if !Path::new(server_path).is_file() {
        return false;
    }
    let mut cmd = Command::new(server_path);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    match cmd.spawn() {
        Ok(mut child) => {
            let _ = std::thread::Builder::new()
                .name("mozc-server-reap".into())
                .spawn(move || {
                    let _ = child.wait();
                });
            true
        }
        Err(_) => false,
    }
}

/// Discover a reachable Mozc IPC socket, trying all matching abstract sockets
/// (multi-user safe) before falling back to `$XDG_CONFIG_HOME/mozc/session.ipc`
/// or `$HOME/.mozc/session.ipc`.
fn discover_reachable_endpoint() -> Option<SocketEndpoint> {
    if let Ok(contents) = fs::read_to_string("/proc/net/unix") {
        for line in contents.lines() {
            let Some(at_pos) = line.find('@') else {
                continue;
            };
            let path = line[at_pos + 1..].trim();
            if path.starts_with("tmp/.mozc.") && path.contains(".session") {
                let ep = SocketEndpoint::Abstract(path.to_string());
                if ep.connect().is_ok() {
                    return Some(ep);
                }
            }
        }
    }

    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        let ep = SocketEndpoint::Path(PathBuf::from(xdg).join("mozc/session.ipc"));
        if ep.connect().is_ok() {
            return Some(ep);
        }
    }

    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        let ep = SocketEndpoint::Path(PathBuf::from(home).join(".mozc/session.ipc"));
        if ep.connect().is_ok() {
            return Some(ep);
        }
    }

    None
}
