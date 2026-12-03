//! Discover stable Linux serial identities and temporarily reserve the selected ports.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, ErrorKind, Read as _, Write as _},
    os::fd::AsRawFd as _,
    path::{Path, PathBuf},
};

use super::{Device, MAX_ALIASES, Transport, node_transport, valid_alias};
use crate::resources::linux_device::CharacterDevice;

pub(crate) struct Inventory {
    pub(crate) devices: Vec<Device>,
    dev: PathBuf,
    aliases: BTreeMap<String, Node>,
}

#[derive(Debug, PartialEq, Eq)]
struct Node {
    name: String,
    transport: Transport,
    file: CharacterDevice,
}

pub(crate) struct Reservation {
    file: File,
    exclusive: bool,
    original_terminal: Option<libc::termios>,
}

impl Inventory {
    pub(crate) fn read() -> Result<Self, String> {
        Self::read_at(Path::new("/dev"))
    }

    fn read_at(dev: &Path) -> Result<Self, String> {
        let dev = dev.canonicalize().map_err(|error| error.to_string())?;
        let mut aliases = BTreeMap::new();
        let mut devices = BTreeMap::<u64, Device>::new();
        let mut scanned = 0;
        for kind in ["by-id", "by-path"] {
            let directory = dev.join("serial").join(kind);
            let entries = match fs::read_dir(&directory) {
                Ok(entries) => entries,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(format!("Cannot list {}: {error}", directory.display())),
            };
            for entry in entries {
                scanned += 1;
                if scanned > MAX_ALIASES {
                    return Err("The serial inventory exceeds its alias limit.".into());
                }
                let entry = entry.map_err(|error| error.to_string())?;
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let alias = format!("{kind}/{name}");
                if !valid_alias(&alias) {
                    continue;
                }
                let Some(node) = Node::resolve(&dev, &alias)? else {
                    continue;
                };
                let device = devices.entry(node.file.number).or_insert_with(|| Device {
                    node: node.name.clone(),
                    transport: node.transport,
                    aliases: Vec::new(),
                });
                if device.transport != node.transport {
                    return Err(
                        "The same serial device has conflicting transport identities.".into(),
                    );
                }
                if node.name < device.node {
                    device.node.clone_from(&node.name);
                }
                device.aliases.push(alias.clone());
                aliases.insert(alias, node);
            }
        }
        let mut devices = devices.into_values().collect::<Vec<_>>();
        for device in &mut devices {
            device.aliases.sort();
        }
        devices.sort_by(|first, second| first.aliases.cmp(&second.aliases));
        Ok(Self {
            devices,
            dev,
            aliases,
        })
    }

    pub(crate) fn check_access<'a>(
        &self,
        selected: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), String> {
        let failures = self
            .claim(selected)?
            .into_iter()
            .filter_map(|(alias, mut port)| {
                port.release()
                    .err()
                    .map(|error| format!("Cannot release serial device {alias}: {error}"))
            })
            .collect::<Vec<_>>();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("\n"))
        }
    }

    pub(crate) fn claim<'a>(
        &self,
        selected: impl IntoIterator<Item = &'a str>,
    ) -> Result<Vec<(&'a str, Reservation)>, String> {
        let mut ports = Vec::new();
        let checked = (|| {
            for alias in selected {
                let node = self
                    .aliases
                    .get(alias)
                    .ok_or_else(|| format!("Serial device {alias} was not inventoried."))?;
                node.require_same_alias(&self.dev, alias)?;
                let port = Reservation::open(&self.dev.join(&node.name), &node.file)
                    .map_err(|error| format!("Cannot claim serial device {alias}: {error}"))?;
                ports.push((alias, node, port));
            }
            // Confirm all selections while the claims are still held together.
            for (alias, node, _) in &ports {
                node.require_same_alias(&self.dev, alias)?;
            }
            Ok(())
        })();
        let Err(error) = checked else {
            return Ok(ports
                .into_iter()
                .map(|(alias, _, port)| (alias, port))
                .collect());
        };
        let mut errors = vec![error];
        for (alias, _, mut port) in ports {
            if let Err(error) = port.release() {
                errors.push(format!("Cannot release serial device {alias}: {error}"));
            }
        }
        Err(errors.join("\n"))
    }
}

impl Node {
    fn resolve(dev: &Path, alias: &str) -> Result<Option<Self>, String> {
        let path = dev.join("serial").join(alias);
        let resolve = || -> io::Result<Option<Self>> {
            if !path.symlink_metadata()?.file_type().is_symlink() {
                return Ok(None);
            }
            let resolved = path.canonicalize()?;
            let Some(name) = resolved.strip_prefix(dev).ok().and_then(Path::to_str) else {
                return Ok(None);
            };
            let Some(transport) = node_transport(name) else {
                return Ok(None);
            };
            Ok(
                CharacterDevice::read(&resolved.symlink_metadata()?).map(|file| Self {
                    name: name.into(),
                    transport,
                    file,
                }),
            )
        };
        match resolve() {
            Ok(node) => Ok(node),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("Cannot inspect {}: {error}", path.display())),
        }
    }

    fn require_same_alias(&self, dev: &Path, alias: &str) -> Result<(), String> {
        if Self::resolve(dev, alias)?.as_ref() != Some(self) {
            return Err(format!(
                "Serial device {alias} changed during access verification. Run inventory again."
            ));
        }
        Ok(())
    }
}

impl Reservation {
    fn open(path: &Path, expected: &CharacterDevice) -> io::Result<Self> {
        let file = expected.open_locked(path)?;
        claim_tty(&file)?;
        Ok(Self {
            file,
            exclusive: true,
            original_terminal: None,
        })
    }

    /// Begin nonblocking 8N1 operation and discard preactivation bytes.
    #[allow(unsafe_code)]
    pub(crate) fn activate(&mut self, baud: u32) -> io::Result<()> {
        let speed = match baud {
            9600 => libc::B9600,
            19200 => libc::B19200,
            38400 => libc::B38400,
            57600 => libc::B57600,
            115200 => libc::B115200,
            _ => return Err(io::Error::other("unsupported baud rate")),
        };
        let fd = self.file.as_raw_fd();
        let original = terminal_settings(&self.file)?;
        let mut raw = original;
        // Both setters accept the initialized terminal structure and a live tty descriptor.
        unsafe {
            libc::cfmakeraw(&raw mut raw);
            raw.c_iflag &= !(libc::IXOFF | libc::IXANY);
            raw.c_cflag &= !(libc::CRTSCTS | libc::CSTOPB);
            raw.c_cflag |= libc::CLOCAL | libc::CREAD;
            raw.c_cc[libc::VMIN] = 1;
            raw.c_cc[libc::VTIME] = 0;
            check_terminal(libc::cfsetispeed(&raw mut raw, speed))?;
            check_terminal(libc::cfsetospeed(&raw mut raw, speed))?;
            check_terminal(libc::tcsetattr(fd, libc::TCSANOW, &raw const raw))?;
        }
        self.original_terminal = Some(original);
        // Input queued while cold does not belong to this execution.
        check_terminal(unsafe { libc::tcflush(fd, libc::TCIFLUSH) })
    }

    pub(crate) fn receive(&mut self, output: &mut [u8]) -> io::Result<usize> {
        match self.file.read(output) {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                Ok(0)
            }
            result => result,
        }
    }

    /// Queue the Host's prevalidated frame without waiting for the tty.
    pub(crate) fn send_frame(&mut self, frame: &[u8; 10]) -> io::Result<bool> {
        match self.file.write(frame) {
            Ok(length) if length == frame.len() => Ok(true),
            Ok(_) => Err(io::Error::other(
                "the tty accepted only part of the request",
            )),
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    #[allow(unsafe_code)]
    pub(crate) fn discard_input(&self) -> io::Result<()> {
        // The descriptor refers to the claimed tty and only its receive queue is discarded.
        check_terminal(unsafe { libc::tcflush(self.file.as_raw_fd(), libc::TCIFLUSH) })
    }

    #[allow(unsafe_code)]
    pub(crate) fn release(&mut self) -> Result<(), String> {
        let restore = self.original_terminal.as_ref().map_or(Ok(()), |original| {
            // The original structure came from this still-open tty.
            check_terminal(unsafe {
                libc::tcsetattr(self.file.as_raw_fd(), libc::TCSANOW, original)
            })
        });
        self.original_terminal = None;
        let clear = if self.exclusive {
            clear_exclusive(&self.file)
        } else {
            Ok(())
        };
        if clear.is_ok() {
            self.exclusive = false;
        }
        match (restore, clear) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), Ok(())) => Err(format!("cannot restore tty settings: {error}")),
            (Ok(()), Err(error)) => Err(format!("cannot release exclusive tty: {error}")),
            (Err(restore), Err(clear)) => Err(format!(
                "cannot restore tty settings: {restore}; cannot release exclusive tty: {clear}"
            )),
        }
    }
}

#[allow(unsafe_code)]
fn terminal_settings(file: &File) -> io::Result<libc::termios> {
    let mut settings = std::mem::MaybeUninit::<libc::termios>::uninit();
    // tcgetattr initializes the supplied terminal structure on success.
    unsafe {
        check_terminal(libc::tcgetattr(file.as_raw_fd(), settings.as_mut_ptr()))?;
        Ok(settings.assume_init())
    }
}

fn check_terminal(result: libc::c_int) -> io::Result<()> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

#[cfg(test)]
impl Reservation {
    pub(crate) fn fixture_pair() -> (Self, File) {
        let (master, path) = tests::terminal();
        let identity = CharacterDevice::read(&path.metadata().unwrap()).unwrap();
        (Self::open(&path, &identity).unwrap(), master)
    }
}

#[allow(unsafe_code)]
fn claim_tty(file: &File) -> io::Result<()> {
    let fd = file.as_raw_fd();
    let mut existing: libc::c_int = 0;
    // TIOCGEXCL writes one c_int to the live pointer. TIOCEXCL takes no argument.
    unsafe {
        if libc::ioctl(fd, libc::TIOCGEXCL, &raw mut existing) == -1 {
            return Err(io::Error::last_os_error());
        }
        if existing != 0 {
            return Err(io::Error::other("the tty already has an exclusive owner"));
        }
        if libc::ioctl(fd, libc::TIOCEXCL) == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[allow(unsafe_code)]
fn clear_exclusive(file: &File) -> io::Result<()> {
    // TIOCNXCL accepts a valid live tty descriptor and takes no argument.
    if unsafe { libc::ioctl(file.as_raw_fd(), libc::TIOCNXCL) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{ffi::CStr, os::unix::fs::symlink};

    use rustix::fs::{Mode, OFlags, open};

    use super::*;

    #[allow(unsafe_code)]
    pub(super) fn terminal() -> (File, PathBuf) {
        let master = File::from(
            open(
                "/dev/ptmx",
                OFlags::RDWR | OFlags::CLOEXEC | OFlags::NONBLOCK,
                Mode::empty(),
            )
            .unwrap(),
        );
        let mut path = [0; 128];
        // The master is live, and ptsname_r writes at most the length of this buffer.
        let path = unsafe {
            assert_eq!(libc::unlockpt(master.as_raw_fd()), 0);
            assert_eq!(
                libc::ptsname_r(master.as_raw_fd(), path.as_mut_ptr(), path.len()),
                0
            );
            CStr::from_ptr(path.as_ptr())
        }
        .to_str()
        .unwrap();
        (master, path.into())
    }

    #[test]
    fn a_tty_can_be_claimed_once_until_explicit_release_or_drop() {
        let (_master, path) = terminal();
        let identity = CharacterDevice::read(&path.metadata().unwrap()).unwrap();
        let mut claim = Reservation::open(&path, &identity).unwrap();
        assert!(Reservation::open(&path, &identity).is_err());
        claim.release().unwrap();
        drop(claim);
        let claim = Reservation::open(&path, &identity).unwrap();
        drop(claim);
        assert!(Reservation::open(&path, &identity).is_ok());
    }

    #[test]
    fn a_replacement_path_or_nonterminal_character_node_cannot_be_claimed() {
        let (_master, path) = terminal();
        let identity = CharacterDevice::read(&path.metadata().unwrap()).unwrap();
        let dev_null = Path::new("/dev/null");
        let null_identity = CharacterDevice::read(&dev_null.metadata().unwrap()).unwrap();
        let temporary = tempfile::tempdir().unwrap();
        let replacement_path = temporary.path().join("ttyS0");
        symlink(&path, &replacement_path).unwrap();
        assert!(Reservation::open(&replacement_path, &identity).is_err());
        assert!(Reservation::open(&path, &null_identity).is_err());
        assert!(Reservation::open(dev_null, &null_identity).is_err());
        assert!(Reservation::open(&path, &identity).is_ok());
    }

    #[test]
    fn activation_discards_cold_input_and_release_restores_the_original_terminal() {
        let (mut master, path) = terminal();
        let identity = CharacterDevice::read(&path.metadata().unwrap()).unwrap();
        let mut claim = Reservation::open(&path, &identity).unwrap();
        let original = terminal_settings(&claim.file).unwrap();
        master.write_all(b"cold sample\n").unwrap();
        claim.activate(115200).unwrap();
        let mut bytes = [0; 8];
        assert_eq!(claim.receive(&mut bytes).unwrap(), 0);
        master.write_all(&[0x13, 0x11, 0xff, 0x0d]).unwrap();
        let mut length = 0;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while length < 4 {
            length += claim.receive(&mut bytes[length..]).unwrap();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(bytes[..length], [0x13, 0x11, 0xff, 0x0d]);
        claim.release().unwrap();
        let restored = terminal_settings(&claim.file).unwrap();
        assert_eq!(restored.c_iflag, original.c_iflag);
        assert_eq!(restored.c_oflag, original.c_oflag);
        assert_eq!(restored.c_lflag, original.c_lflag);
        assert_eq!(restored.c_cflag, original.c_cflag);
        assert_eq!(restored.c_cc, original.c_cc);
    }
}
