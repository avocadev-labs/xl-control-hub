//! One connection to a PRK-4 instance: length-prefixed JSON frames, `hello` on connect.

use nix::errno::Errno;
use nix::sys::socket::{MsgFlags, recv};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use crate::config::LINK_TIMEOUT;

/// Protocol version this hub speaks.
pub const PROTOCOL_VERSION: u64 = 1;

/// Largest frame accepted.
const MAX_FRAME: usize = 1 << 20;

/// A PRK-4 instance as announced in its `hello`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// Socket file stem, `<pid>-<instance>`; the key the picker uses.
    pub key: String,
    pub path: PathBuf,
    pub pid: u64,
    pub instance: u64,
    /// Host track name, when the plugin knows it.
    pub track: Option<String>,
    pub version: String,
    /// The `hello`'s `plugin`: [`PRK4_PLUGIN`], [`DFAM_PLUGIN`], [`QUASAR_PLUGIN`] or [`LIRA_PLUGIN`] (decides the Hub profile).
    pub plugin: String,
}

/// `hello` `plugin` of PRK-4.
pub const PRK4_PLUGIN: &str = "PRK-4";
/// `hello` `plugin` of DFAM Companion (its H19a link, DECISIONS #28).
pub const DFAM_PLUGIN: &str = "DFAM COMPANION";
/// `hello` `plugin` of the QUASAR-23 standalone (its link v1 server, QUASAR D-13; DECISIONS #30).
pub const QUASAR_PLUGIN: &str = "QUASAR-23";
/// `hello` `plugin` of the LIRA-8 standalone (its link v1 server, LIRA-8 plan L1; DECISIONS #32).
pub const LIRA_PLUGIN: &str = "LIRA-8";

impl Instance {
    /// True for a DFAM Companion instance (DFAM profile instead of PRK-4's).
    pub fn is_dfam(&self) -> bool {
        self.plugin == DFAM_PLUGIN
    }

    /// True for a QUASAR-23 instance (QUASAR-23 profile).
    pub fn is_quasar(&self) -> bool {
        self.plugin == QUASAR_PLUGIN
    }

    /// True for a LIRA-8 instance (LIRA-8 profile).
    pub fn is_lira(&self) -> bool {
        self.plugin == LIRA_PLUGIN
    }

    /// The pid from the socket name (`<pid>-<instance>`), which the stale rule checks; 0 if the
    /// name does not carry one.
    pub fn pid_from_key(&self) -> u32 {
        super::stale::socket_pid(&self.path).unwrap_or(0)
    }

    /// One line for the status log and the picker.
    pub fn label(&self) -> String {
        let track = self.track.as_deref().unwrap_or("no track name");
        format!("{} {} #{} ({track}, pid {})", self.plugin, self.version, self.instance, self.pid)
    }
}

/// Writes one frame: 4-byte big-endian length, then the JSON bytes.
pub fn write_frame(out: &mut impl Write, json: &[u8]) -> io::Result<()> {
    let len = u32::try_from(json.len()).map_err(|_| io::Error::from(ErrorKind::InvalidInput))?;
    out.write_all(&len.to_be_bytes())?;
    out.write_all(json)?;
    out.flush()
}

/// Reads one frame (blocking, subject to the stream's read timeout).
pub fn read_frame(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut body = vec![0u8; len];
    input.read_exact(&mut body)?;
    Ok(body)
}

fn read_json(stream: &mut UnixStream) -> io::Result<Value> {
    serde_json::from_slice(&read_frame(stream)?).map_err(|_| ErrorKind::InvalidData.into())
}

/// A connected PRK-4 instance.
pub struct LinkClient {
    stream: UnixStream,
    pub instance: Instance,
    /// Events (every frame that is not a reply) read while waiting for a reply.
    events: VecDeque<Value>,
}

/// The only Plugin → Hub frame types that answer a request (`docs/LINK_PROTOCOL.md`). Every
/// other type is an event, so an event type added by a newer PRK-4 is queued, never taken as a
/// reply (which would shift every later reply by one).
const REPLY_TYPES: [&str; 4] = ["params", "value", "ok", "error"];

fn is_reply(frame: &Value) -> bool {
    frame["type"].as_str().is_some_and(|t| REPLY_TYPES.contains(&t))
}

impl LinkClient {
    /// Connects and reads `hello`. Fails when nobody listens (stale file), the reply is not a
    /// PRK-4, DFAM Companion, QUASAR-23 or LIRA-8 hello, or its protocol version differs.
    pub fn connect(path: &Path) -> io::Result<Self> {
        let mut stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(LINK_TIMEOUT))?;
        stream.set_write_timeout(Some(LINK_TIMEOUT))?;
        let hello = read_json(&mut stream)?;
        let instance = parse_hello(path, &hello).ok_or(ErrorKind::InvalidData)?;
        Ok(Self { stream, instance, events: VecDeque::new() })
    }

    /// Sends a request and returns the next reply frame
    /// (events that arrive in between are kept for [`Self::events`]).
    pub fn request(&mut self, request: &Value) -> io::Result<Value> {
        write_frame(&mut self.stream, request.to_string().as_bytes())?;
        loop {
            let reply = read_json(&mut self.stream)?;
            if is_reply(&reply) {
                return Ok(reply);
            }
            self.events.push_back(reply);
        }
    }

    /// Events received so far, without blocking when none are waiting. Once a frame has started
    /// it is read whole (subject to the read timeout).
    pub fn events(&mut self) -> io::Result<Vec<Value>> {
        while self.frame_waiting()? {
            let frame = read_json(&mut self.stream)?;
            self.events.push_back(frame);
        }
        Ok(self.events.drain(..).collect())
    }

    fn frame_waiting(&mut self) -> io::Result<bool> {
        let flags = MsgFlags::MSG_PEEK | MsgFlags::MSG_DONTWAIT;
        match recv(self.stream.as_raw_fd(), &mut [0u8; 1], flags) {
            Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
            Ok(_) => Ok(true),
            Err(Errno::EAGAIN) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
}

fn parse_hello(path: &Path, hello: &Value) -> Option<Instance> {
    let plugin =
        hello["plugin"].as_str().filter(|p| [PRK4_PLUGIN, DFAM_PLUGIN, QUASAR_PLUGIN, LIRA_PLUGIN].contains(p))?;
    if hello["type"] != "hello" {
        return None;
    }
    if hello["v"].as_u64() != Some(PROTOCOL_VERSION) {
        return None;
    }
    Some(Instance {
        key: path.file_stem()?.to_str()?.to_owned(),
        path: path.to_path_buf(),
        pid: hello["pid"].as_u64()?,
        instance: hello["instance"].as_u64()?,
        track: hello["track"].as_str().map(str::to_owned),
        version: hello["version"].as_str().unwrap_or("?").to_owned(),
        plugin: plugin.to_owned(),
    })
}
