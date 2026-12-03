//! Own the camera arena and pin each delivered frame until its callback returns.
use std::{
    fs::File,
    io::{self, Write},
    os::{fd::AsFd, unix::fs::FileExt as _},
    sync::{Arc, Mutex, MutexGuard},
};

use phoxal::native::camera::{BUFFER_SLOTS, BufferId, Layout, Token, send_buffer};

/// Producer for one native camera stream. The arena is allocated once per layout.
#[derive(Clone)]
pub struct Publisher(Arc<Arena>);

struct Arena {
    writer: File,
    reader: File,
    layout: Layout,
    buffer: BufferId,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    pins: [usize; BUFFER_SLOTS],
    latest: Option<Token>,
    sequence: u64,
    last_capture_ns: u64,
}

impl Arena {
    fn state(&self) -> io::Result<MutexGuard<'_, State>> {
        self.state
            .lock()
            .map_err(|_| io::Error::other("camera arena unavailable"))
    }
}

impl Publisher {
    pub fn new(layout: Layout) -> io::Result<Self> {
        let temporary = tempfile::NamedTempFile::new()?;
        temporary.as_file().set_len(layout.buffer_len())?;
        let reader = File::open(temporary.path())?;
        let buffer = BufferId::of(&reader.metadata()?);
        // Keep the inode alive through descriptors only. The Host never receives a path.
        let writer = temporary.into_file();
        Ok(Self(Arc::new(Arena {
            writer,
            reader,
            layout,
            buffer,
            state: Mutex::new(State::default()),
        })))
    }

    /// Publish a complete frame. Unread frames are superseded by the newest.
    /// Returns `None` when the writable slots are pinned, and counts the dropped capture.
    /// The previous complete frame remains available if a write fails.
    pub fn publish(&self, captured_at_ns: u64, pixels: &[u8]) -> io::Result<Option<u64>> {
        let arena = &self.0;
        if pixels.len() != arena.layout.byte_len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "camera frame length differs from layout",
            ));
        }
        let mut state = arena.state()?;
        if captured_at_ns < state.last_capture_ns {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "camera clock ran backwards",
            ));
        }
        state.sequence = state
            .sequence
            .checked_add(1)
            .ok_or_else(|| io::Error::other("camera sequence exhausted"))?;
        state.last_capture_ns = captured_at_ns;
        let current_slot = state.latest.map(Token::slot);
        let Some(slot) =
            state.pins.iter().enumerate().find_map(|(slot, &pins)| {
                (pins == 0 && Some(slot) != current_slot).then_some(slot)
            })
        else {
            return Ok(None);
        };
        let token = Token::new(arena.buffer, slot, state.sequence, captured_at_ns)?;
        let offset = arena.layout.offset(slot);
        // Invalidate a superseded reference before reusing its bytes.
        arena
            .writer
            .write_all_at(&[0; Token::ENCODED_LEN], offset)?;
        arena
            .writer
            .write_all_at(pixels, offset + Token::ENCODED_LEN as u64)?;
        arena.writer.write_all_at(&token.encode(), offset)?;
        state.latest = Some(token);
        Ok(Some(state.sequence))
    }

    pub(super) fn attach(&self, control: impl AsFd + Write) -> io::Result<()> {
        send_buffer(control, &self.0.reader, self.0.layout)
    }

    pub(super) fn subscribe(&self) -> Subscription {
        Subscription {
            arena: self.0.clone(),
            last_received: 0,
        }
    }

    pub(super) fn acquire(&self) -> io::Result<Option<Lease>> {
        self.subscribe().acquire()
    }

    pub(super) fn layout(&self) -> Layout {
        self.0.layout
    }
}

pub(super) struct Subscription {
    arena: Arc<Arena>,
    last_received: u64,
}

impl Subscription {
    pub(super) fn acquire(&self) -> io::Result<Option<Lease>> {
        let mut state = self.arena.state()?;
        let Some(token) = state
            .latest
            .filter(|token| token.sequence() > self.last_received)
        else {
            return Ok(None);
        };
        let pins = &mut state.pins[token.slot()];
        *pins = pins
            .checked_add(1)
            .ok_or_else(|| io::Error::other("camera subscriber limit exceeded"))?;
        Ok(Some(Lease {
            arena: self.arena.clone(),
            token,
        }))
    }

    pub(super) fn received(&mut self, token: Token) {
        self.last_received = token.sequence();
    }
}

pub(super) struct Lease {
    arena: Arc<Arena>,
    token: Token,
}

impl Lease {
    pub(super) fn token(&self) -> Token {
        self.token
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Ok(mut state) = self.arena.state() {
            state.pins[self.token.slot()] -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Publisher;
    use phoxal::native::camera::{BUFFER_SLOTS, Format, Layout, Reader};
    use std::{io::ErrorKind, os::unix::net::UnixStream};

    fn depth_layout() -> Layout {
        Layout::new(2, 2, Format::Depth16, [2., 2., 0.5, 0.5]).unwrap()
    }

    fn reader_for(source: &Publisher) -> Reader {
        let (owner, consumer) = UnixStream::pair().unwrap();
        source.attach(owner).unwrap();
        Reader::attach(consumer).unwrap()
    }

    #[test]
    fn two_pinned_frames_leave_a_current_frame_and_drop_new_captures() {
        let layout = depth_layout();
        let source = Publisher::new(layout).unwrap();
        let mut reader = reader_for(&source);
        let consumer = source.subscribe();
        assert!(consumer.acquire().unwrap().is_none());

        assert_eq!(source.publish(1, &[1; 8]).unwrap(), Some(1));
        let first = consumer.acquire().unwrap().unwrap();
        assert_eq!(source.publish(2, &[2; 8]).unwrap(), Some(2));
        let second = consumer.acquire().unwrap().unwrap();
        assert_eq!(source.publish(3, &[3; 8]).unwrap(), Some(3));
        assert_eq!(source.publish(4, &[4; 8]).unwrap(), None);
        assert_eq!(consumer.acquire().unwrap().unwrap().token().sequence(), 3);
        assert_eq!(reader.read(first.token()).unwrap().pixels, [1; 8]);
        assert_eq!(reader.read(second.token()).unwrap().pixels, [2; 8]);
        assert!(reader.read(second.token()).is_err());
        drop(first);
        assert_eq!(source.publish(5, &[5; 8]).unwrap(), Some(5));
        let latest = consumer.acquire().unwrap().unwrap();
        assert_eq!(reader.read(latest.token()).unwrap().pixels, [5; 8]);
        assert_eq!(
            reader.read(latest.token()).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(
            source.0.writer.metadata().unwrap().len(),
            layout.offset(BUFFER_SLOTS),
        );
    }

    #[test]
    fn replaced_and_foreign_references_fail_without_discarding_a_new_frame() {
        let layout = depth_layout();
        let source = Publisher::new(layout).unwrap();
        let other = Publisher::new(layout).unwrap();
        let mut reader = reader_for(&source);
        let consumer = source.subscribe();
        source.publish(1, &[1; 8]).unwrap();
        let overwritten = consumer.acquire().unwrap().unwrap().token();
        other.publish(1, &[2; 8]).unwrap();
        let foreign = other.subscribe().acquire().unwrap().unwrap();
        assert!(
            reader
                .read(foreign.token())
                .unwrap_err()
                .to_string()
                .contains("different buffer")
        );
        source.publish(2, &[2; 8]).unwrap();
        source.publish(3, &[3; 8]).unwrap();
        assert!(
            reader
                .read(overwritten)
                .unwrap_err()
                .to_string()
                .contains("no longer available")
        );

        assert_eq!(
            source.publish(4, &[4; 7]).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        assert_eq!(
            source.publish(2, &[2; 8]).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        let latest = consumer.acquire().unwrap().unwrap();
        assert_eq!(latest.token().sequence(), 3);
        assert_eq!(reader.read(latest.token()).unwrap().pixels, [3; 8]);
    }
}
