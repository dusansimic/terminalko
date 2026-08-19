//! Pseudo-terminal creation.
//!
//! The agent owns every master descriptor. It keeps its own copy open for the
//! life of the session, which is what stops the child receiving SIGHUP when a
//! window goes away.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::pty::{OpenptFlags, grantpt, ioctl_tiocgptpeer, openpt, unlockpt};
use rustix::termios::{Winsize, tcgetwinsize, tcsetwinsize};

/// Opens a pty pair.
///
/// The master is opened without a controlling terminal: the agent must not
/// acquire one, only the child may.
///
/// # Errors
///
/// If the kernel refuses to allocate a pty.
pub fn open() -> io::Result<(OwnedFd, OwnedFd)> {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
    grantpt(&master)?;
    unlockpt(&master)?;

    // TIOCGPTPEER hands back the peer directly, avoiding the race in resolving
    // and reopening the pts name.
    let peer = ioctl_tiocgptpeer(&master, OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;

    // The agent reads the master from a main loop and must never block in it.
    // The flag lives on the file description, so the window's duplicate is
    // non-blocking too — which is what VTE wants anyway.
    let flags = fcntl_getfl(&master)?;
    fcntl_setfl(&master, flags | OFlags::NONBLOCK)?;

    Ok((master, peer))
}

/// Tells the kernel the terminal's size, so that the child's `SIGWINCH` and
/// `ioctl` report what the window actually shows.
///
/// # Errors
///
/// If the descriptor is not a terminal.
pub fn set_size(pty: BorrowedFd<'_>, columns: u16, rows: u16) -> io::Result<()> {
    let mut size = tcgetwinsize(pty).unwrap_or(Winsize {
        ws_row: rows,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    });

    size.ws_col = columns;
    size.ws_row = rows;

    tcsetwinsize(pty, size)?;
    Ok(())
}

/// The size currently set on a pty.
///
/// # Errors
///
/// If the descriptor is not a terminal.
pub fn size(pty: BorrowedFd<'_>) -> io::Result<(u16, u16)> {
    let size = tcgetwinsize(pty)?;
    Ok((size.ws_col, size.ws_row))
}

/// A pty pair, closing both ends when dropped.
#[derive(Debug)]
pub struct Pair {
    pub master: OwnedFd,
    pub peer: OwnedFd,
}

impl Pair {
    /// # Errors
    ///
    /// If the kernel refuses to allocate a pty.
    pub fn open() -> io::Result<Self> {
        let (master, peer) = open()?;
        Ok(Self { master, peer })
    }

    #[must_use]
    pub fn master(&self) -> BorrowedFd<'_> {
        self.master.as_fd()
    }
}
