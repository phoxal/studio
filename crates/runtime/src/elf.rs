//! Bounded Linux executable header admission shared by the VM and Development Host.

use std::io;

pub const MAX_APPLICATION_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplicationTarget {
    Aarch64,
    ArmHardFloat,
}

impl ApplicationTarget {
    /// Check the ELF header's class, architecture and ABI before staging an application.
    /// This does not inspect program segments or establish the ARM instruction set revision.
    pub fn validate_elf(self, bytes: &[u8]) -> io::Result<()> {
        let (class, machine, size, size_offset, architecture) = match self {
            Self::Aarch64 => (2, 183, 64, 52, "AArch64"),
            Self::ArmHardFloat => (1, 40, 52, 40, "ARM hard-float"),
        };
        let invalid_header = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "The Linux Host executable must have a complete little-endian {architecture} ELF header within 64 MiB"
                ),
            )
        };
        let header = bytes
            .get(..size)
            .filter(|_| bytes.len() <= MAX_APPLICATION_BYTES)
            .ok_or_else(invalid_header)?;
        let word = |offset: usize| u16::from_le_bytes([header[offset], header[offset + 1]]);
        if !header.starts_with(b"\x7fELF")
            || header[4..7] != [class, 1, 1]
            || !matches!(word(16), 2 | 3) // ET_EXEC or ET_DYN, the latter includes PIE.
            || word(18) != machine
            || header[20..24] != 1_u32.to_le_bytes()
            || usize::from(word(size_offset)) != size
        {
            return Err(invalid_header());
        }
        if self == Self::ArmHardFloat {
            const EABI_MASK: u32 = 0xff00_0000;
            const EABI_5: u32 = 0x0500_0000;
            const SOFT_FLOAT: u32 = 0x200;
            const HARD_FLOAT: u32 = 0x400;
            let flags = u32::from_le_bytes([header[36], header[37], header[38], header[39]]);
            if flags & EABI_MASK != EABI_5 || flags & (SOFT_FLOAT | HARD_FLOAT) != HARD_FLOAT {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "The ARM Linux Host executable must declare EABI5 hard-float",
                ));
            }
        }
        Ok(())
    }
}
