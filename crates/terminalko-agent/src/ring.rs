//! The buffer of output produced while no window was attached.
//!
//! Reattaching replays this, which is why a session that ran unattended still
//! shows its recent output. It is deliberately *not* a full scrollback: the
//! terminal grid lives in the window and dies with it. See
//! `docs/spec/session-agent.md`.

use std::collections::VecDeque;

/// How much output to keep per session while it is detached.
pub const DEFAULT_CAPACITY: usize = 2 * 1024 * 1024;

#[derive(Debug)]
pub struct Ring {
    capacity: usize,
    bytes: VecDeque<u8>,
    /// Whether anything had to be dropped, so the window can say so rather than
    /// showing a silent gap.
    truncated: bool,
}

impl Default for Ring {
    fn default() -> Self {
        Self::new(DEFAULT_CAPACITY)
    }
}

impl Ring {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            bytes: VecDeque::new(),
            truncated: false,
        }
    }

    /// Appends output, dropping the oldest bytes if that would exceed capacity.
    pub fn extend(&mut self, data: &[u8]) {
        if self.capacity == 0 {
            self.truncated |= !data.is_empty();
            return;
        }

        // Anything beyond the last `capacity` bytes of `data` is already
        // unreachable, so copy only the tail.
        let tail = if data.len() > self.capacity {
            self.truncated = true;
            &data[data.len() - self.capacity..]
        } else {
            data
        };

        self.bytes.extend(tail);

        while self.bytes.len() > self.capacity {
            self.bytes.pop_front();
            self.truncated = true;
        }
    }

    /// Everything held, oldest first.
    #[must_use]
    pub fn contents(&self) -> Vec<u8> {
        self.bytes.iter().copied().collect()
    }

    /// Takes everything out, leaving the buffer empty.
    pub fn take(&mut self) -> Vec<u8> {
        self.truncated = false;
        self.bytes.drain(..).collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Whether output had to be dropped to stay within capacity.
    #[must_use]
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_comes_back_in_order() {
        let mut ring = Ring::new(64);
        ring.extend(b"first ");
        ring.extend(b"second");

        assert_eq!(ring.contents(), b"first second");
        assert!(!ring.is_truncated());
    }

    #[test]
    fn the_oldest_output_is_dropped_first() {
        let mut ring = Ring::new(8);
        ring.extend(b"0123456789");

        assert_eq!(ring.contents(), b"23456789");
        assert!(
            ring.is_truncated(),
            "the window should be told about the gap"
        );
    }

    #[test]
    fn a_single_write_larger_than_the_buffer_keeps_its_tail() {
        let mut ring = Ring::new(4);
        ring.extend(b"abcdefgh");

        assert_eq!(ring.contents(), b"efgh");
        assert_eq!(ring.len(), 4);
    }

    #[test]
    fn taking_empties_the_buffer_and_clears_the_gap_flag() {
        let mut ring = Ring::new(4);
        ring.extend(b"abcdef");
        assert!(ring.is_truncated());

        assert_eq!(ring.take(), b"cdef");
        assert!(ring.is_empty());
        assert!(!ring.is_truncated());
        assert_eq!(ring.take(), b"");
    }

    #[test]
    fn a_zero_capacity_buffer_keeps_nothing_but_admits_it() {
        let mut ring = Ring::new(0);
        ring.extend(b"lost");

        assert!(ring.is_empty());
        assert!(ring.is_truncated());
    }

    #[test]
    fn arbitrary_bytes_survive() {
        let mut ring = Ring::new(16);
        let data = [0x00, 0xff, 0x1b, 0x9b, 0x07];
        ring.extend(&data);

        assert_eq!(ring.contents(), data);
    }
}
