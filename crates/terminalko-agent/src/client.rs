//! Talking to the agent, and starting one when there is none.
//!
//! Used by the window and by tests. Reading is non-blocking so a GTK main loop
//! can drive it from a descriptor watch; writing blocks, because the messages
//! are small and the socket is local.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use terminalko_proto::{Event, Request};

use crate::{fdpass, paths};

/// How long to keep trying to reach an agent that is still starting.
const STARTUP_PATIENCE: Duration = Duration::from_secs(5);
const RETRY_INTERVAL: Duration = Duration::from_millis(25);

/// A connection to the agent.
#[derive(Debug)]
pub struct Client {
    socket: UnixStream,
    inbound: Vec<u8>,
    /// Descriptors that have arrived but whose announcing message has not been
    /// parsed yet. A stream socket may deliver two frames in one read, so a
    /// descriptor cannot be assumed to belong to the frame in hand.
    pending_fds: VecDeque<OwnedFd>,
}

impl Client {
    /// Connects to a running agent.
    ///
    /// # Errors
    ///
    /// If no agent is listening, or the socket cannot be reached.
    pub fn connect(socket_path: &Path) -> io::Result<Self> {
        let socket = UnixStream::connect(socket_path)?;
        socket.set_nonblocking(true)?;

        Ok(Self {
            socket,
            inbound: Vec::new(),
            pending_fds: VecDeque::new(),
        })
    }

    /// Connects, starting an agent if none is listening.
    ///
    /// `agent_program` is the executable to start. The agent detaches itself, so
    /// it keeps running when this process exits — which is the point.
    ///
    /// # Errors
    ///
    /// If the agent cannot be started or does not become reachable.
    pub fn connect_or_start(agent_program: &Path) -> io::Result<Self> {
        let socket_path = paths::socket_path();

        if let Ok(client) = Self::connect(&socket_path) {
            return Ok(client);
        }

        start_agent(agent_program)?;

        let deadline = Instant::now() + STARTUP_PATIENCE;
        let mut last_error = None;

        while Instant::now() < deadline {
            match Self::connect(&socket_path) {
                Ok(client) => return Ok(client),
                Err(error) => last_error = Some(error),
            }
            std::thread::sleep(RETRY_INTERVAL);
        }

        Err(last_error
            .unwrap_or_else(|| io::Error::other("the agent did not start listening in time")))
    }

    /// The socket, for attaching a main-loop watch.
    #[must_use]
    pub fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }

    /// Sends a request.
    ///
    /// # Errors
    ///
    /// If the message cannot be encoded or the socket rejects it.
    pub fn send(&mut self, request: &Request) -> io::Result<()> {
        let frame = terminalko_proto::encode(request).map_err(io::Error::other)?;
        write_all(self.socket.as_fd(), &frame, None)
    }

    /// Takes the next event off the connection, if a whole one has arrived.
    ///
    /// The descriptor accompanying [`Event::Attached`] is returned with it.
    ///
    /// # Errors
    ///
    /// If the connection fails or a message is malformed. `Ok(None)` means
    /// nothing has arrived yet; a closed connection reports
    /// [`io::ErrorKind::UnexpectedEof`].
    pub fn poll_event(&mut self) -> io::Result<Option<(Event, Option<OwnedFd>)>> {
        self.fill()?;

        let event: Option<Event> =
            terminalko_proto::decode(&mut self.inbound).map_err(io::Error::other)?;

        let Some(event) = event else {
            return Ok(None);
        };

        let descriptor = if matches!(event, Event::Attached { .. }) {
            self.pending_fds.pop_front()
        } else {
            None
        };

        Ok(Some((event, descriptor)))
    }

    /// Waits for the next event, for callers that have no main loop — tests, and
    /// the command line.
    ///
    /// # Errors
    ///
    /// As [`Self::poll_event`], plus a timeout.
    pub fn wait_for_event(
        &mut self,
        timeout: Duration,
    ) -> io::Result<Option<(Event, Option<OwnedFd>)>> {
        let deadline = Instant::now() + timeout;

        while Instant::now() < deadline {
            if let Some(event) = self.poll_event()? {
                return Ok(Some(event));
            }
            std::thread::sleep(RETRY_INTERVAL);
        }

        Ok(None)
    }

    /// Reads whatever is available into the inbound buffer.
    fn fill(&mut self) -> io::Result<()> {
        let mut buffer = [0_u8; 16384];

        loop {
            match fdpass::receive(self.socket.as_fd(), &mut buffer) {
                Ok(received) if received.is_eof() => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "the agent closed the connection",
                    ));
                }
                Ok(received) => {
                    self.inbound.extend_from_slice(&buffer[..received.bytes]);
                    self.pending_fds.extend(received.fds);
                    if received.bytes < buffer.len() {
                        return Ok(());
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

/// Writes a whole frame, optionally with a descriptor attached to its first
/// `sendmsg`.
///
/// # Errors
///
/// If the socket fails. A socket that is not ready is waited on rather than
/// treated as an error, because a frame must not be left half-written.
pub fn write_all(
    socket: BorrowedFd<'_>,
    bytes: &[u8],
    fd: Option<BorrowedFd<'_>>,
) -> io::Result<()> {
    let mut offset = 0;
    let mut attachment = fd;

    while offset < bytes.len() {
        match fdpass::send(socket, &bytes[offset..], attachment) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "the socket accepted nothing",
                ));
            }
            Ok(sent) => {
                offset += sent;
                // The descriptor rides on the first chunk only.
                attachment = None;
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(RETRY_INTERVAL);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }

    Ok(())
}

/// Starts an agent that will outlive this process.
///
/// A single `setsid` is enough: the new process leads its own session, and when
/// this process exits the agent is simply reparented rather than killed. A second
/// fork would only avoid a zombie entry, which does not matter here because the
/// window never waits for it.
fn start_agent(program: &Path) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let mut command = Command::new(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());

    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()?;
            Ok(())
        });
    }

    let child = command.spawn()?;
    // Deliberately not waited on: the agent outlives us.
    std::mem::forget(child);

    Ok(())
}
