//! Native GPIO v2 reservations. The line descriptor owns the kernel claim.

use std::{
    io,
    os::fd::{FromRawFd as _, OwnedFd},
    path::Path,
};

use rustix::ioctl::{self, Opcode, Updater, opcode};

use crate::gpio_review::{Mode, ReviewedLine};

use super::{LINE_ATTRIBUTES, LineAttribute, NAME_SIZE, chip_info, line_info, name, open_chip};

const INPUT: u64 = 1 << 2;
const OUTPUT: u64 = 1 << 3;
const OUTPUT_VALUES: u32 = 2;

#[repr(C, align(8))]
#[derive(Default)]
struct ConfigAttribute {
    attribute: LineAttribute,
    mask: u64,
}

#[repr(C, align(8))]
#[derive(Default)]
struct Config {
    flags: u64,
    count: u32,
    padding: [u32; 5],
    attributes: [ConfigAttribute; LINE_ATTRIBUTES],
}

#[repr(C, align(8))]
struct Request {
    offsets: [u32; 64],
    consumer: [u8; NAME_SIZE],
    config: Config,
    lines: u32,
    event_buffer_size: u32,
    padding: [u32; 5],
    fd: i32,
}

#[repr(C, align(8))]
struct Values {
    bits: u64,
    mask: u64,
}

const _: () = {
    assert!(size_of::<ConfigAttribute>() == 24);
    assert!(size_of::<Config>() == 272);
    assert!(size_of::<Request>() == 592);
    assert!(size_of::<Values>() == 16);
    assert!(std::mem::offset_of!(Request, config) == 288);
    assert!(std::mem::offset_of!(Request, fd) == 588);
};

pub(crate) struct LineRequest(OwnedFd);

impl LineRequest {
    /// Reserve a single reviewed line with its electrical configuration as-is.
    pub(crate) fn reserve(line: &ReviewedLine) -> Result<Self, String> {
        let path = Path::new("/dev").join(&line.device);
        let claim = || -> io::Result<Self> {
            let chip = open_chip(&path)?;
            let info = chip_info(&chip)?;
            let changed = || io::Error::other("GPIO identity changed after review");
            if name(&info.name) != Ok(line.device.as_str())
                || name(&info.label) != Ok(line.chip.as_str())
                || line.offset >= info.lines
            {
                return Err(changed());
            }
            let info = line_info(&chip, line.offset)?;
            let observed = name(&info.name).map_err(|_| changed())?;
            if info.offset != line.offset
                || (!observed.is_empty()).then_some(observed) != line.line_name.as_deref()
            {
                return Err(changed());
            }
            Self::reserve_verified(&chip, line.offset)
        };
        claim().map_err(|error| {
            format!(
                "Cannot reserve GPIO line {} on {}: {error}",
                line.offset,
                path.display(),
            )
        })
    }

    #[allow(
        unsafe_code,
        reason = "GPIO v2 claim ioctl and its transferred descriptor"
    )]
    fn reserve_verified(chip: &std::fs::File, offset: u32) -> io::Result<Self> {
        const GET_LINE: Opcode = opcode::read_write::<Request>(0xb4, 0x07);
        let mut request = Request {
            offsets: [0; 64],
            consumer: [0; NAME_SIZE],
            config: Config::default(),
            lines: 1,
            event_buffer_size: 0,
            padding: [0; 5],
            fd: -1,
        };
        request.offsets[0] = offset;
        let consumer = b"phoxal-test";
        request.consumer[..consumer.len()].copy_from_slice(consumer);
        // SAFETY: Linux reads and updates this initialized, checked gpio_v2_line_request.
        unsafe { ioctl::ioctl(chip, Updater::<GET_LINE, Request>::new(&mut request)) }?;
        if request.fd < 0 {
            return Err(io::Error::other("GPIO claim returned no line descriptor"));
        }
        // SAFETY: On success, the kernel transfers a new descriptor for this line.
        Ok(Self(unsafe { OwnedFd::from_raw_fd(request.fd) }))
    }

    #[allow(unsafe_code, reason = "GPIO v2 line configuration ioctl")]
    pub(crate) fn configure(&self, mode: Mode) -> Result<(), String> {
        const SET_CONFIG: Opcode = opcode::read_write::<Config>(0xb4, 0x0d);
        let mut config = Config::default();
        match mode {
            Mode::Input {} => config.flags = INPUT,
            Mode::Output { safe } => {
                config.flags = OUTPUT;
                config.count = 1;
                // Set direction and the first safe value together in the kernel.
                config.attributes[0] = ConfigAttribute {
                    attribute: LineAttribute {
                        id: OUTPUT_VALUES,
                        padding: 0,
                        value: u64::from(safe),
                    },
                    mask: 1,
                };
            }
        }
        // SAFETY: This checked gpio_v2_line_config belongs to the single reserved line.
        unsafe { ioctl::ioctl(&self.0, Updater::<SET_CONFIG, Config>::new(&mut config)) }
            .map_err(|error| error.to_string())
    }

    #[allow(unsafe_code, reason = "GPIO v2 line read ioctl")]
    pub(crate) fn read(&self) -> Result<bool, String> {
        const GET: Opcode = opcode::read_write::<Values>(0xb4, 0x0e);
        let mut values = Values { bits: 0, mask: 1 };
        // SAFETY: The checked gpio_v2_line_values requests only index 0 of this owned line.
        unsafe { ioctl::ioctl(&self.0, Updater::<GET, Values>::new(&mut values)) }
            .map_err(|error| error.to_string())?;
        Ok(values.bits & 1 != 0)
    }

    #[allow(unsafe_code, reason = "GPIO v2 line write ioctl")]
    pub(crate) fn write(&self, value: bool) -> Result<(), String> {
        const SET: Opcode = opcode::read_write::<Values>(0xb4, 0x0f);
        let mut values = Values {
            bits: u64::from(value),
            mask: 1,
        };
        // SAFETY: The checked gpio_v2_line_values addresses only index 0 of this owned line.
        unsafe { ioctl::ioctl(&self.0, Updater::<SET, Values>::new(&mut values)) }
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use crate::resources::AccessError;
    use std::time::{Duration, Instant};

    use crate::{gpio_inventory, gpio_review, resources::GpioOwner};

    use super::*;

    #[test]
    #[ignore = "requires an isolated QEMU PL061 chip and mounted debugfs"]
    fn virtual_gpio_reservations_preserve_direction_until_activation_and_release() {
        let chip = open_chip(Path::new("/dev/gpiochip0")).unwrap();
        assert_eq!(name(&chip_info(&chip).unwrap().label), Ok("9030000.pl061"));
        let request = gpio_review::Request::from_json(
            br#"{
                "schema": 1, "target": "aarch64-unknown-linux-gnu", "host": "computer/cpu",
                "requirements": [
                    {"occurrence": ["indicator"], "requirement": "output", "interfaces": ["computer/gpio"]},
                    {"occurrence": ["button"], "requirement": "input", "interfaces": ["computer/gpio"]}
                ]
            }"#,
        )
        .unwrap();
        let bindings = gpio_review::Bindings::from_json(
            br#"{
                "schema": 1, "target": "aarch64-unknown-linux-gnu", "host": "computer/cpu",
                "bindings": [
                    {"occurrence": ["indicator"], "requirement": "output", "interface": "computer/gpio",
                     "chip": "9030000.pl061", "offset": 0, "mode": {"direction": "output", "safe": false}},
                    {"occurrence": ["button"], "requirement": "input", "interface": "computer/gpio",
                     "chip": "9030000.pl061", "offset": 1, "mode": {"direction": "input"}}
                ]
            }"#,
        )
        .unwrap();
        let anticipated =
            gpio_review::review(&request, &bindings, &gpio_inventory::inspect().unwrap()).unwrap();
        let directions =
            || [0, 1].map(|offset| line_info(&chip, offset).unwrap().flags & (INPUT | OUTPUT));
        let before = directions();
        let mut owner = GpioOwner::default();
        let mut lease = owner.reserve_local(&request, &bindings).unwrap();
        assert_eq!(directions(), before);
        for offset in [0, 1] {
            assert_ne!(
                line_info(&chip, offset).unwrap().flags & super::super::LINE_USED,
                0
            );
        }
        let busy = LineRequest::reserve(&anticipated.bindings[0])
            .err()
            .unwrap();
        assert!(
            busy.contains(&io::Error::from(rustix::io::Errno::BUSY).to_string()),
            "{busy}"
        );
        assert!(owner.reserve_local(&request, &bindings).is_err());
        assert!(lease.release().is_empty());
        assert_eq!(directions(), before);

        let indicator = ["indicator"];
        let button = ["button"];
        let lease = owner.reserve_local(&request, &bindings).unwrap();
        let ((mut output, mut input), mut lease) = lease
            .prepare(
                &[(&indicator, "output"), (&button, "input")],
                |mut grants| {
                    Ok((
                        grants.gpio_output(&indicator, "output")?,
                        grants.gpio_input(&button, "input")?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(directions(), before);
        assert_eq!(
            output.write_until(true, Instant::now() + Duration::from_secs(30)),
            Err(AccessError::Inactive)
        );
        assert_eq!(input.read(), Err(AccessError::Inactive));

        let observed_output = || {
            let details = std::fs::read_to_string("/sys/kernel/debug/gpio").unwrap();
            let line = details
                .lines()
                .find(|line| line.contains("phoxal-test") && line.contains(" out "))
                .unwrap_or_else(|| panic!("kernel reports no phoxal-test output: {details}"));
            line.split_whitespace().any(|field| field == "hi")
        };
        lease.activate().unwrap();
        assert_eq!(directions(), [OUTPUT, INPUT]);
        assert!(!observed_output());
        assert_eq!(input.read(), Ok(false));
        output
            .write_until(true, Instant::now() + Duration::from_secs(30))
            .unwrap();
        assert!(observed_output());
        assert!(lease.release().is_empty());
        assert_eq!(
            output.write_until(true, Instant::now() + Duration::from_secs(30)),
            Err(AccessError::Inactive)
        );
        assert_eq!(input.read(), Err(AccessError::Inactive));
        assert!(
            LineRequest::reserve(&anticipated.bindings[0])
                .unwrap()
                .read()
                == Ok(false)
        );
        assert!(owner.reserve_local(&request, &bindings).is_ok());
    }
}
