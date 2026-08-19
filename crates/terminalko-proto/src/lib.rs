//! The wire protocol between Terminalko and `terminalko-agent`.
//!
//! Frames are a four-byte big-endian length followed by a CBOR body. CBOR
//! rather than JSON because terminal output is bytes, not text, and CBOR carries
//! byte strings without escaping them.
//!
//! A PTY file descriptor travels out of band, attached to the same `sendmsg`
//! call as the [`Event::Attached`] frame that announces it. See
//! `docs/spec/session-agent.md`.

use serde::{Deserialize, Serialize};

/// Bumped whenever a message changes shape. A mismatch is refused rather than
/// guessed at, because the two sides can be different builds during an upgrade —
/// which happens routinely in development, where a rebuilt window may meet an
/// agent that is still running from before.
///
/// * 1 — first version
/// * 2 — `SessionInfo` carries `program`; `Event::Running` added
/// * 3 — `Request::StartContainer` and `Event::ContainerStopped` added
pub const PROTOCOL_VERSION: u32 = 3;

/// Frames larger than this are refused. Nothing legitimate approaches it, and
/// the length prefix arrives from another process.
pub const MAX_FRAME_LEN: usize = 8 * 1024 * 1024;

/// Length prefix width.
pub const LENGTH_PREFIX: usize = 4;

/// What a session is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// Configured but not running.
    Stopped,
    Starting,
    Running {
        pid: i32,
        /// Whether a window currently holds the pty.
        attached: bool,
    },
    Exited {
        code: i32,
    },
    Failed {
        error: String,
    },
}

impl State {
    #[must_use]
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running { .. })
    }
}

/// A session as the agent sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub state: State,
    /// Working directory, when the agent knows it.
    pub cwd: Option<String>,
    /// What the session is running now — the pty's foreground job — when it is
    /// running and readable.
    pub program: Option<String>,
}

/// What the agent should run for a session. The agent reads configuration from
/// GSettings itself; a spec is sent only for sessions that exist nowhere but in
/// the running window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSpec {
    pub id: String,
    /// Empty means the user's shell.
    pub command: Vec<String>,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
    pub persistent: bool,
}

/// Something a session could connect to, as the agent found it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerSummary {
    /// Runtime nickname: `podman`, `docker`, `toolbox` or `distrobox`.
    pub runtime: String,
    pub name: String,
    pub image: String,
    pub running: bool,
}

/// Window to agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    Hello {
        version: u32,
        pid: i32,
    },
    ListSessions,
    /// Starts a configured session, or an ad-hoc one when a spec is given.
    Start {
        id: String,
        spec: Option<SessionSpec>,
    },
    /// Takes over the pty. The agent replies with [`Event::Attached`] and the
    /// descriptor.
    Attach {
        id: String,
        columns: u16,
        rows: u16,
    },
    /// Gives the pty back. Sent once the window has dropped its descriptor.
    Detach {
        id: String,
    },
    /// Sends a signal to the session's process group.
    Signal {
        id: String,
        signal: i32,
    },
    /// Ends a session, whatever its restart policy says.
    Stop {
        id: String,
    },
    ReloadConfig,
    /// Asks what a new session could connect to: ssh hosts from the user's
    /// configuration, and containers from whichever runtimes are installed.
    Discover,
    /// Brings a container session's container up, once, without changing what
    /// the session is configured to do.
    StartContainer {
        id: String,
    },
}

/// Agent to window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    Welcome {
        version: u32,
        pid: i32,
    },
    Sessions(Vec<SessionInfo>),
    /// Accompanied by the pty descriptor. `replay` is the output buffered while
    /// nothing was attached, to be fed to the terminal *before* the descriptor
    /// is installed so that history and live output stay in order.
    Attached {
        id: String,
        pid: i32,
        cwd: Option<String>,
        #[serde(with = "serde_bytes")]
        replay: Vec<u8>,
    },
    StateChanged {
        id: String,
        state: State,
    },
    Exited {
        id: String,
        code: i32,
        will_restart: bool,
    },
    /// What a session is running now — the pty's foreground job — so a window can
    /// label it with something more useful than the shell.
    Running {
        id: String,
        /// Short name of the foreground program, empty if it could not be read.
        program: String,
        /// Whether that program runs as root, whatever the session's type says.
        is_root: bool,
    },
    Error {
        id: Option<String>,
        message: String,
    },
    Discovered {
        hosts: Vec<String>,
        containers: Vec<ContainerSummary>,
    },
    /// A container session was asked to start, its container is not running, and
    /// it is not configured to start it. Said separately from an error so a
    /// window can offer to start it rather than only complain.
    ContainerStopped {
        id: String,
        name: String,
        runtime: String,
    },
}

/// Minimal byte-string support so `replay` is encoded as CBOR bytes rather than
/// an array of integers.
mod serde_bytes {
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(bytes)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Vec<u8>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a byte string")
            }

            fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<Self::Value, E> {
                Ok(bytes.to_vec())
            }

            fn visit_byte_buf<E: serde::de::Error>(self, bytes: Vec<u8>) -> Result<Self::Value, E> {
                Ok(bytes)
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut bytes = Vec::with_capacity(seq.size_hint().unwrap_or_default());
                while let Some(byte) = seq.next_element::<u8>()? {
                    bytes.push(byte);
                }
                Ok(bytes)
            }
        }

        deserializer.deserialize_bytes(Visitor)
    }
}

/// Something went wrong framing or parsing a message.
#[derive(Debug)]
pub enum Error {
    /// The body could not be encoded or decoded.
    Codec(String),
    /// A length prefix claimed more than [`MAX_FRAME_LEN`].
    TooLarge(usize),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Codec(message) => write!(formatter, "malformed message: {message}"),
            Self::TooLarge(length) => {
                write!(formatter, "message of {length} bytes exceeds the limit")
            }
        }
    }
}

impl std::error::Error for Error {}

/// Encodes a message as a length-prefixed frame.
///
/// # Errors
///
/// If the value cannot be represented in CBOR.
pub fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, Error> {
    let mut body = Vec::new();
    ciborium::into_writer(message, &mut body).map_err(|error| Error::Codec(error.to_string()))?;

    if body.len() > MAX_FRAME_LEN {
        return Err(Error::TooLarge(body.len()));
    }

    let mut frame = Vec::with_capacity(LENGTH_PREFIX + body.len());
    let length = u32::try_from(body.len()).map_err(|_| Error::TooLarge(body.len()))?;
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(&body);

    Ok(frame)
}

/// Takes one message off the front of `buffer`, if a whole one is there.
///
/// Returns `Ok(None)` when more bytes are needed. Consumed bytes are removed
/// from `buffer`.
///
/// # Errors
///
/// If the frame is longer than [`MAX_FRAME_LEN`] or its body is malformed.
pub fn decode<T: for<'de> Deserialize<'de>>(buffer: &mut Vec<u8>) -> Result<Option<T>, Error> {
    if buffer.len() < LENGTH_PREFIX {
        return Ok(None);
    }

    let mut prefix = [0_u8; LENGTH_PREFIX];
    prefix.copy_from_slice(&buffer[..LENGTH_PREFIX]);
    let length = u32::from_be_bytes(prefix) as usize;

    if length > MAX_FRAME_LEN {
        return Err(Error::TooLarge(length));
    }

    let total = LENGTH_PREFIX + length;
    if buffer.len() < total {
        return Ok(None);
    }

    let message = ciborium::from_reader(&buffer[LENGTH_PREFIX..total])
        .map_err(|error| Error::Codec(error.to_string()))?;
    buffer.drain(..total);

    Ok(Some(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_survives_a_round_trip() {
        let request = Request::Attach {
            id: "abc".to_owned(),
            columns: 80,
            rows: 24,
        };

        let mut buffer = encode(&request).expect("encodes");
        let decoded: Option<Request> = decode(&mut buffer).expect("decodes");

        assert_eq!(decoded, Some(request));
        assert!(buffer.is_empty(), "the frame should be consumed");
    }

    #[test]
    fn replay_bytes_stay_bytes() {
        // Terminal output is arbitrary bytes, including invalid UTF-8.
        let event = Event::Attached {
            id: "abc".to_owned(),
            pid: 42,
            cwd: None,
            replay: vec![0x00, 0xff, 0x1b, b'[', b'0', b'm'],
        };

        let mut buffer = encode(&event).expect("encodes");
        let decoded: Option<Event> = decode(&mut buffer).expect("decodes");

        assert_eq!(decoded, Some(event));
    }

    #[test]
    fn a_stopped_container_survives_a_round_trip() {
        let event = Event::ContainerStopped {
            id: "abc".to_owned(),
            name: "api".to_owned(),
            runtime: "podman".to_owned(),
        };

        let mut buffer = encode(&event).expect("encodes");
        assert_eq!(decode::<Event>(&mut buffer).expect("decodes"), Some(event));
    }

    #[test]
    fn what_a_session_is_running_survives_a_round_trip() {
        let event = Event::Running {
            id: "abc".to_owned(),
            program: "vim".to_owned(),
            is_root: true,
        };

        let mut buffer = encode(&event).expect("encodes");
        assert_eq!(decode::<Event>(&mut buffer).expect("decodes"), Some(event));
    }

    #[test]
    fn discovery_survives_a_round_trip() {
        let event = Event::Discovered {
            hosts: vec!["git.example".to_owned()],
            containers: vec![ContainerSummary {
                runtime: "podman".to_owned(),
                name: "api".to_owned(),
                image: "alpine:3".to_owned(),
                running: true,
            }],
        };

        let mut buffer = encode(&event).expect("encodes");
        assert_eq!(decode::<Event>(&mut buffer).expect("decodes"), Some(event));
    }

    #[test]
    fn a_partial_frame_waits_for_the_rest() {
        let full = encode(&Request::ListSessions).expect("encodes");

        for split in 0..full.len() {
            let mut buffer = full[..split].to_vec();
            let decoded: Option<Request> = decode(&mut buffer).expect("no error");
            assert!(decoded.is_none(), "should wait when {split} bytes are in");
            assert_eq!(buffer.len(), split, "nothing should be consumed");
        }
    }

    #[test]
    fn several_frames_in_one_buffer_are_read_in_order() {
        let mut buffer = encode(&Request::ListSessions).expect("encodes");
        buffer.extend(encode(&Request::ReloadConfig).expect("encodes"));

        assert_eq!(
            decode::<Request>(&mut buffer).expect("decodes"),
            Some(Request::ListSessions)
        );
        assert_eq!(
            decode::<Request>(&mut buffer).expect("decodes"),
            Some(Request::ReloadConfig)
        );
        assert_eq!(decode::<Request>(&mut buffer).expect("decodes"), None);
    }

    #[test]
    fn an_absurd_length_prefix_is_refused() {
        let mut buffer = u32::MAX.to_be_bytes().to_vec();
        buffer.extend_from_slice(b"whatever");

        let outcome = decode::<Request>(&mut buffer);

        assert!(matches!(outcome, Err(Error::TooLarge(_))));
    }

    #[test]
    fn a_malformed_body_is_refused_without_consuming_it() {
        let mut buffer = 3_u32.to_be_bytes().to_vec();
        buffer.extend_from_slice(&[0xff, 0xff, 0xff]);

        assert!(matches!(
            decode::<Request>(&mut buffer),
            Err(Error::Codec(_))
        ));
    }
}
