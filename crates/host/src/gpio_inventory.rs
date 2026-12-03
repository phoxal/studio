//! Local GPIO chip and line metadata from the Linux character-device API.

use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Chip {
    pub device: String,
    pub label: String,
    pub lines: Vec<Line>,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub offset: u32,
    pub name: Option<String>,
    /// The kernel reported this line unavailable for a new request at inspection time.
    pub used: bool,
}

/// Inspect the GPIO character devices exposed under `/dev` in device-name order.
/// Returns an error if an exposed chip cannot be inspected in full.
pub fn inspect() -> Result<Vec<Chip>, String> {
    #[cfg(target_os = "linux")]
    {
        linux::inspect()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("Local GPIO inventory is available on Linux development Hosts.".into())
    }
}

#[cfg(any(target_os = "linux", test))]
pub(crate) mod linux {
    use std::{ffi::OsString, io};

    use super::{Chip, Line};

    #[cfg(target_os = "linux")]
    mod request;
    #[cfg(target_os = "linux")]
    pub(crate) use request::LineRequest;

    const MAX_CHIPS: usize = 64;
    const MAX_LINES: u32 = 4_096;
    const NAME_SIZE: usize = 32;
    const LINE_ATTRIBUTES: usize = 10;
    const LINE_USED: u64 = 1;

    // The layouts in include/uapi/linux/gpio.h are shared by the 32-bit and 64-bit APIs.
    #[repr(C)]
    #[derive(Default)]
    struct ChipInfo {
        name: [u8; NAME_SIZE],
        label: [u8; NAME_SIZE],
        lines: u32,
    }

    #[repr(C, align(8))]
    #[derive(Default)]
    struct LineAttribute {
        id: u32,
        padding: u32,
        value: u64,
    }

    #[repr(C, align(8))]
    #[derive(Default)]
    struct LineInfo {
        name: [u8; NAME_SIZE],
        consumer: [u8; NAME_SIZE],
        offset: u32,
        num_attrs: u32,
        flags: u64,
        attrs: [LineAttribute; LINE_ATTRIBUTES],
        padding: [u32; 4],
    }

    // The sizes are also embedded in the kernel's ioctl request numbers.
    const _: () = {
        assert!(size_of::<ChipInfo>() == 68);
        assert!(size_of::<LineAttribute>() == 16);
        assert!(size_of::<LineInfo>() == 256);
        assert!(std::mem::offset_of!(LineInfo, flags) == 72);
        assert!(std::mem::offset_of!(LineInfo, attrs) == 80);
    };

    #[cfg(target_os = "linux")]
    pub(super) fn inspect() -> Result<Vec<Chip>, String> {
        use std::os::unix::fs::FileTypeExt as _;

        let directory = std::path::Path::new("/dev");
        let entries = std::fs::read_dir(directory)
            .map_err(|error| format!("Cannot enumerate GPIO devices in /dev: {error}"))?;
        // Raspberry Pi OS can expose a compatibility symlink beside the kernel node.
        // Discover the actual character devices and keep acquisition anchored to their names.
        let devices = device_names(entries.map(|entry| {
            entry.and_then(|entry| Ok((entry.file_name(), entry.file_type()?.is_char_device())))
        }))?;
        let mut remaining = MAX_LINES;
        let mut chips = Vec::with_capacity(devices.len());
        for device in devices {
            let path = directory.join(&device);
            let file = open_chip(&path).map_err(|error| {
                format!("Cannot open {} for GPIO inventory: {error}", path.display())
            })?;
            let info = chip_info(&file).map_err(|error| {
                format!("Cannot get GPIO chip info for {}: {error}", path.display())
            })?;
            let chip = read_chip(&device, info, remaining, |offset| line_info(&file, offset))?;
            remaining -= chip.lines.len() as u32;
            chips.push(chip);
        }
        Ok(chips)
    }

    fn device_names(
        entries: impl IntoIterator<Item = io::Result<(OsString, bool)>>,
    ) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        for entry in entries {
            let (name, character_device) =
                entry.map_err(|error| format!("Cannot enumerate GPIO devices in /dev: {error}"))?;
            if !character_device {
                continue;
            }
            let Some(name) = name.to_str() else { continue };
            let Some(index) = name.strip_prefix("gpiochip") else {
                continue;
            };
            if !index
                .parse::<u32>()
                .is_ok_and(|number| number.to_string() == index)
            {
                continue;
            }
            if names.len() == MAX_CHIPS {
                return Err(format!("GPIO inventory exceeds {MAX_CHIPS} chips."));
            }
            names.push(name.to_owned());
        }
        names.sort_unstable();
        if names.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err("GPIO device names changed during enumeration.".into());
        }
        Ok(names)
    }

    #[cfg(target_os = "linux")]
    fn open_chip(path: &std::path::Path) -> io::Result<std::fs::File> {
        use rustix::fs::{self, Mode, OFlags};
        use std::os::unix::fs::FileTypeExt;

        let unexpected =
            || io::Error::new(io::ErrorKind::InvalidData, "expected a character device");
        if !std::fs::symlink_metadata(path)?
            .file_type()
            .is_char_device()
        {
            return Err(unexpected());
        }
        let fd = fs::open(
            path,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW,
            Mode::empty(),
        )?;
        let file = std::fs::File::from(fd);
        if !file.metadata()?.file_type().is_char_device() {
            return Err(unexpected());
        }
        Ok(file)
    }

    #[cfg(target_os = "linux")]
    #[allow(
        unsafe_code,
        reason = "GPIO chip metadata ioctl with the Linux UAPI layout"
    )]
    fn chip_info(file: &std::fs::File) -> io::Result<ChipInfo> {
        use rustix::ioctl::{self, Getter, Opcode, opcode};

        const GET_CHIP_INFO: Opcode = opcode::read::<ChipInfo>(0xb4, 0x01);
        // SAFETY: The GPIO chip ioctl writes a complete `gpiochip_info` to the
        // supplied buffer, with the matching checked C layout and integer fields.
        Ok(unsafe { ioctl::ioctl(file, Getter::<GET_CHIP_INFO, ChipInfo>::new()) }?)
    }

    #[cfg(target_os = "linux")]
    #[allow(
        unsafe_code,
        reason = "GPIO line metadata ioctl with the Linux UAPI layout"
    )]
    fn line_info(file: &std::fs::File, offset: u32) -> io::Result<LineInfo> {
        use rustix::ioctl::{self, Opcode, Updater, opcode};

        const GET_LINE_INFO: Opcode = opcode::read_write::<LineInfo>(0xb4, 0x05);
        let mut info = LineInfo {
            offset,
            ..LineInfo::default()
        };
        // SAFETY: The GPIO line info ioctl reads the supplied offset and writes
        // the metadata into this exclusive, initialized `gpio_v2_line_info` buffer.
        unsafe { ioctl::ioctl(file, Updater::<GET_LINE_INFO, LineInfo>::new(&mut info)) }?;
        Ok(info)
    }

    fn read_chip(
        device: &str,
        info: ChipInfo,
        remaining: u32,
        mut read_line: impl FnMut(u32) -> io::Result<LineInfo>,
    ) -> Result<Chip, String> {
        let text = |bytes, field| {
            name(bytes)
                .map_err(|error| format!("Invalid GPIO chip {field} for /dev/{device}: {error}"))
        };
        if text(&info.name, "name")? != device {
            return Err(format!("GPIO chip name does not match /dev/{device}."));
        }
        let label = text(&info.label, "label")?.to_owned();
        if info.lines > remaining {
            return Err(format!(
                "GPIO inventory exceeds {MAX_LINES} lines at /dev/{device}."
            ));
        }
        let mut lines = Vec::with_capacity(info.lines as usize);
        for offset in 0..info.lines {
            let invalid =
                |error| format!("Cannot inspect GPIO line {offset} on /dev/{device}: {error}");
            let line = read_line(offset).map_err(|error| invalid(error.to_string()))?;
            if line.offset != offset || line.num_attrs as usize > LINE_ATTRIBUTES {
                return Err(invalid("invalid kernel line metadata".into()));
            }
            let name = name(&line.name).map_err(|error| invalid(error.into()))?;
            lines.push(Line {
                offset,
                name: (!name.is_empty()).then(|| name.to_owned()),
                used: line.flags & LINE_USED != 0,
            });
        }
        Ok(Chip {
            device: device.to_owned(),
            label,
            lines,
        })
    }

    fn name(bytes: &[u8; NAME_SIZE]) -> Result<&str, &'static str> {
        let value =
            std::ffi::CStr::from_bytes_until_nul(bytes).map_err(|_| "missing terminator")?;
        value.to_str().map_err(|_| "invalid UTF-8")
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::mem::{align_of, offset_of};

        fn kernel_text(value: &[u8]) -> [u8; NAME_SIZE] {
            let mut bytes = [0; NAME_SIZE];
            bytes[..value.len()].copy_from_slice(value);
            bytes
        }

        fn chip(lines: u32) -> ChipInfo {
            ChipInfo {
                name: kernel_text(b"gpiochip3"),
                lines,
                ..ChipInfo::default()
            }
        }

        #[test]
        fn matches_linux_gpio_uapi_layout() {
            assert_eq!(align_of::<ChipInfo>(), 4);
            assert_eq!(offset_of!(ChipInfo, lines), 64);
            assert_eq!(align_of::<LineAttribute>(), 8);
            assert_eq!(offset_of!(LineAttribute, value), 8);
            assert_eq!(align_of::<LineInfo>(), 8);
            assert_eq!(offset_of!(LineInfo, offset), 64);
            assert_eq!(offset_of!(LineInfo, num_attrs), 68);
            assert_eq!(offset_of!(LineInfo, padding), 240);
        }

        #[test]
        fn enumerates_only_canonical_device_names_in_sorted_order() {
            let entries = [
                ("gpiochip3", true),
                ("gpiochip10", true),
                ("gpiochip4", false),
                ("gpiochip03", true),
                ("gpiochip+5", true),
                ("gpiochip", true),
                ("null", true),
            ];
            let devices = device_names(
                entries.map(|(name, character)| Ok((OsString::from(name), character))),
            )
            .unwrap();
            assert_eq!(devices, ["gpiochip10", "gpiochip3"]);
            assert!(device_names([]).unwrap().is_empty());
            let overflow =
                (0..=MAX_CHIPS).map(|chip| Ok((OsString::from(format!("gpiochip{chip}")), true)));
            assert!(device_names(overflow).unwrap_err().contains("64 chips"));
        }

        #[test]
        fn returns_line_names_and_only_the_kernel_used_flag() {
            let mut observed = Vec::new();
            let chip = read_chip("gpiochip3", chip(2), 2, |offset| {
                observed.push(offset);
                let info = match offset {
                    0 => LineInfo {
                        name: kernel_text(b"GPIO23"),
                        flags: LINE_USED,
                        ..LineInfo::default()
                    },
                    _ => LineInfo {
                        offset,
                        flags: 1 << 2,
                        ..LineInfo::default()
                    },
                };
                Ok(info)
            })
            .unwrap();
            assert_eq!(observed, [0, 1]);
            assert_eq!(chip.label, "");
            assert_eq!(
                chip.lines,
                [
                    Line {
                        offset: 0,
                        name: Some("GPIO23".into()),
                        used: true
                    },
                    Line {
                        offset: 1,
                        name: None,
                        used: false
                    },
                ]
            );
        }

        #[test]
        fn rejects_malformed_metadata_and_incomplete_observations() {
            let mismatch = read_chip("gpiochip4", chip(0), MAX_LINES, |_| unreachable!());
            assert!(mismatch.unwrap_err().contains("does not match"));
            assert!(name(&[b'A'; NAME_SIZE]).is_err());
            assert!(name(&kernel_text(&[0xff])).is_err());
            let oversized = read_chip("gpiochip3", chip(2), 1, |_| unreachable!());
            assert!(oversized.unwrap_err().contains("exceeds 4096 lines"));
            let bad_offset = read_chip("gpiochip3", chip(1), MAX_LINES, |_| {
                Ok(LineInfo {
                    offset: 1,
                    ..LineInfo::default()
                })
            });
            assert!(
                bad_offset
                    .unwrap_err()
                    .contains("invalid kernel line metadata")
            );
            let incomplete = read_chip("gpiochip3", chip(2), MAX_LINES, |offset| match offset {
                0 => Ok(LineInfo::default()),
                _ => Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "synthetic denial",
                )),
            });
            assert!(
                incomplete
                    .unwrap_err()
                    .contains("line 1 on /dev/gpiochip3: synthetic denial")
            );
        }
    }
}
