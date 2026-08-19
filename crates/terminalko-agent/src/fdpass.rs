//! Sending a descriptor to another process over a unix socket.
//!
//! This is the mechanism the whole agent rests on: a window attaches to a
//! session by receiving the pty master descriptor, then reads and writes it
//! directly, so terminal output never passes through the agent while a window
//! is attached.
//!
//! Descriptors travel as `SCM_RIGHTS` ancillary data on a `sendmsg` call. On a
//! stream socket the ancillary data arrives with the bytes it was sent with, but
//! the byte stream itself has no boundaries, so a reader may see two frames in
//! one read. Received descriptors are therefore queued and matched to the
//! message that announces them, rather than assumed to belong to the frame
//! being parsed.

use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{BorrowedFd, OwnedFd};

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};

/// Sends `bytes` on `socket`, attaching `fd` if given.
///
/// Returns how many bytes were accepted, which may be fewer than offered.
///
/// # Errors
///
/// Any error from `sendmsg`.
pub fn send(socket: BorrowedFd<'_>, bytes: &[u8], fd: Option<BorrowedFd<'_>>) -> io::Result<usize> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut ancillary = SendAncillaryBuffer::new(&mut space);

    // The slice has to outlive the ancillary buffer that borrows it.
    let fds: [BorrowedFd<'_>; 1];
    if let Some(fd) = fd {
        fds = [fd];
        // The buffer is sized for exactly one descriptor, so this cannot fail.
        let _pushed = ancillary.push(SendAncillaryMessage::ScmRights(&fds));
    }

    let sent = sendmsg(
        socket,
        &[IoSlice::new(bytes)],
        &mut ancillary,
        SendFlags::NOSIGNAL,
    )?;

    Ok(sent)
}

/// What one `recvmsg` produced.
#[derive(Debug)]
pub struct Received {
    /// How many bytes were placed in the caller's buffer. Zero means the peer
    /// closed the connection.
    pub bytes: usize,
    /// Descriptors that arrived with those bytes, in order.
    pub fds: Vec<OwnedFd>,
}

impl Received {
    #[must_use]
    pub fn is_eof(&self) -> bool {
        self.bytes == 0 && self.fds.is_empty()
    }
}

/// Reads bytes and any descriptors sent with them.
///
/// # Errors
///
/// Any error from `recvmsg`.
pub fn receive(socket: BorrowedFd<'_>, buffer: &mut [u8]) -> io::Result<Received> {
    // Room for a few descriptors: a well-behaved peer sends one at a time, but
    // the kernel may coalesce ancillary data from several sends.
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(4))];
    let mut ancillary = RecvAncillaryBuffer::new(&mut space);

    let message = recvmsg(
        socket,
        &mut [IoSliceMut::new(buffer)],
        &mut ancillary,
        RecvFlags::CMSG_CLOEXEC,
    )?;

    let mut fds = Vec::new();
    for received in ancillary.drain() {
        if let RecvAncillaryMessage::ScmRights(rights) = received {
            fds.extend(rights);
        }
    }

    Ok(Received {
        bytes: message.bytes,
        fds,
    })
}
