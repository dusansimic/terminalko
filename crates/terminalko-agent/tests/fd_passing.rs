//! The mechanism M3 rests on, proven before anything is built on it: a pty
//! master descriptor crossing a unix socket, and staying usable once the sender
//! has let go of it.

// A panicking assertion is how a test reports failure, so the crate-wide ban on
// unwrap and expect does not apply here.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Read;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;

use terminalko_agent::{fdpass, pty};

/// Reads from a descriptor without needing a `File` wrapper to own it.
fn read_some(fd: &OwnedFd, buffer: &mut [u8]) -> usize {
    let mut file = unsafe {
        use std::os::fd::FromRawFd;
        std::mem::ManuallyDrop::new(std::fs::File::from_raw_fd(fd.as_raw_fd()))
    };
    file.read(buffer).unwrap_or(0)
}

#[test]
fn a_pty_master_survives_the_trip_across_a_socket() {
    let pair = pty::Pair::open().expect("a pty pair");
    let (left, right) = UnixStream::pair().expect("a socket pair");

    let sent = fdpass::send(left.as_fd(), b"attached", Some(pair.master()))
        .expect("the descriptor is sent");
    assert_eq!(sent, b"attached".len());

    let mut buffer = [0_u8; 64];
    let received = fdpass::receive(right.as_fd(), &mut buffer).expect("a message arrives");

    assert_eq!(&buffer[..received.bytes], b"attached");
    assert_eq!(
        received.fds.len(),
        1,
        "exactly one descriptor should arrive"
    );

    // The received descriptor must be the same pty: writing to it appears on the
    // peer end.
    let master = &received.fds[0];
    rustix::io::write(master, b"hello pty\n").expect("write to the received master");

    let mut echoed = [0_u8; 64];
    let count = read_some(&pair.peer, &mut echoed);
    assert!(count > 0, "the peer end should see what was written");
    assert!(
        String::from_utf8_lossy(&echoed[..count]).contains("hello pty"),
        "got {:?}",
        String::from_utf8_lossy(&echoed[..count])
    );
}

#[test]
fn the_descriptor_outlives_the_senders_copy() {
    let (left, right) = UnixStream::pair().expect("a socket pair");

    let peer = {
        let pair = pty::Pair::open().expect("a pty pair");
        fdpass::send(left.as_fd(), b"x", Some(pair.master())).expect("sent");
        // Keep the peer, drop the sender's master: this is what happens when the
        // agent hands a window the pty and later closes its own copy.
        pair.peer
    };

    let mut buffer = [0_u8; 8];
    let received = fdpass::receive(right.as_fd(), &mut buffer).expect("a message arrives");
    let master = received.fds.first().expect("a descriptor arrived");

    rustix::io::write(master, b"still here\n").expect("the received master still works");

    let mut echoed = [0_u8; 64];
    let count = read_some(&peer, &mut echoed);
    assert!(count > 0);
    assert!(String::from_utf8_lossy(&echoed[..count]).contains("still here"));
}

#[test]
fn a_message_without_a_descriptor_carries_none() {
    let (left, right) = UnixStream::pair().expect("a socket pair");

    fdpass::send(left.as_fd(), b"plain", None).expect("sent");

    let mut buffer = [0_u8; 16];
    let received = fdpass::receive(right.as_fd(), &mut buffer).expect("a message arrives");

    assert_eq!(&buffer[..received.bytes], b"plain");
    assert!(received.fds.is_empty());
    assert!(!received.is_eof());
}

#[test]
fn a_closed_peer_reads_as_end_of_file() {
    let (left, right) = UnixStream::pair().expect("a socket pair");
    drop(left);

    let mut buffer = [0_u8; 16];
    let received = fdpass::receive(right.as_fd(), &mut buffer).expect("recvmsg succeeds");

    assert!(received.is_eof());
}

#[test]
fn a_pty_reports_the_size_it_was_given() {
    let pair = pty::Pair::open().expect("a pty pair");

    pty::set_size(pair.master(), 120, 40).expect("the size is accepted");

    assert_eq!(
        pty::size(pair.master()).expect("size reads back"),
        (120, 40)
    );
}
