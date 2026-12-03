//! Extract the sparse raw disk from the verified Ubuntu cloud image.
use flate2::read::DeflateDecoder;
use std::{
    io::{self, Read, Seek, SeekFrom, Write},
    sync::atomic::{AtomicBool, Ordering},
};

const CLUSTER_BITS: u32 = 16;
const CLUSTER: usize = 1 << CLUSTER_BITS;
const ENTRIES: usize = CLUSTER / 8;
const OFFSET: u64 = (1 << 56) - 512;
const COPIED: u64 = 1 << 63;
const COMPRESSED: u64 = 1 << 62;
pub(super) const DISK_SIZE: u64 = 12 << 30;

pub(super) fn expand(
    mut image: impl Read + Seek,
    mut disk: impl Write + Seek,
    cancel: &AtomicBool,
) -> io::Result<()> {
    let mut header = [0; 112];
    image.read_exact(&mut header)?;
    let word = |offset| u32::from_be_bytes(header[offset..offset + 4].try_into().unwrap());
    let long = |offset| u64::from_be_bytes(header[offset..offset + 8].try_into().unwrap());
    let length = long(24);
    let l1_count = length.div_ceil((CLUSTER * ENTRIES) as u64);
    // Pinned profile: QCOW2 v3, 64 KiB clusters, zlib, standard L2 entries and no backing image.
    if &header[..4] != b"QFI\xfb"
        || word(4) != 3
        || long(8) != 0
        || word(20) != CLUSTER_BITS
        || length == 0
        || length > DISK_SIZE
        || !length.is_multiple_of(CLUSTER as u64)
        || word(32) != 0
        || u64::from(word(36)) != l1_count
        || word(60) != 0
        || header[72..96].iter().any(|&byte| byte != 0)
        || word(100) != 112
        || header[104..112].iter().any(|&byte| byte != 0)
    {
        return Err(invalid());
    }
    let mut l1 = vec![0; l1_count as usize * 8];
    read_at(&mut image, offset(long(40), OFFSET)?, &mut l1)?;
    let mut l2 = vec![0; CLUSTER];
    let mut cluster = vec![0; CLUSTER];
    let mut compressed = vec![0; CLUSTER * 2];
    for (table, entry) in l1.as_chunks::<8>().0.iter().copied().enumerate() {
        let entry = u64::from_be_bytes(entry);
        if entry == 0 {
            continue;
        }
        read_at(&mut image, offset(entry, OFFSET | COPIED)?, &mut l2)?;
        for (index, entry) in l2.as_chunks::<8>().0.iter().copied().enumerate() {
            if cancel.load(Ordering::Acquire) {
                return Err(io::Error::other("Preparation cancelled"));
            }
            let logical = ((table * ENTRIES + index) * CLUSTER) as u64;
            if logical >= length {
                break;
            }
            let entry = u64::from_be_bytes(entry);
            if entry & COMPRESSED != 0 {
                // Compressed descriptors store the byte offset and sector count separately.
                const LENGTH_SHIFT: u32 = 62 - (CLUSTER_BITS - 8);
                let start = entry & ((1 << LENGTH_SHIFT) - 1);
                let sectors = ((entry & (COMPRESSED - 1)) >> LENGTH_SHIFT) + 1;
                let bytes = (sectors * 512 - start % 512) as usize;
                if entry & COPIED != 0 || start == 0 {
                    return Err(invalid());
                }
                read_at(&mut image, start, &mut compressed[..bytes])?;
                let mut decoder = DeflateDecoder::new(&compressed[..bytes]);
                decoder.read_exact(&mut cluster)?;
                if decoder.read(&mut [0])? != 0 {
                    return Err(invalid());
                }
            } else {
                if entry & !(OFFSET | COPIED | 1) != 0 {
                    return Err(invalid());
                }
                if entry == 0 || entry & 1 != 0 {
                    continue;
                }
                read_at(&mut image, offset(entry, OFFSET | COPIED)?, &mut cluster)?;
            }
            disk.seek(SeekFrom::Start(logical))?;
            disk.write_all(&cluster)?;
        }
    }
    Ok(())
}

fn offset(entry: u64, allowed: u64) -> io::Result<u64> {
    let offset = entry & OFFSET;
    if entry & !allowed != 0 || offset == 0 || !offset.is_multiple_of(CLUSTER as u64) {
        return Err(invalid());
    }
    Ok(offset)
}

fn read_at(input: &mut (impl Read + Seek), offset: u64, bytes: &mut [u8]) -> io::Result<()> {
    input.seek(SeekFrom::Start(offset))?;
    input.read_exact(bytes)
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Unsupported Ubuntu QCOW2 layout",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn expands_allocated_compressed_and_zero_clusters() {
        let mut image = vec![0; CLUSTER * 5];
        image[..4].copy_from_slice(b"QFI\xfb");
        image[4..8].copy_from_slice(&3u32.to_be_bytes());
        image[20..24].copy_from_slice(&CLUSTER_BITS.to_be_bytes());
        image[24..32].copy_from_slice(&(3 * CLUSTER as u64).to_be_bytes());
        image[36..40].copy_from_slice(&1u32.to_be_bytes());
        image[40..48].copy_from_slice(&(CLUSTER as u64).to_be_bytes());
        image[100..104].copy_from_slice(&112u32.to_be_bytes());
        image[CLUSTER..CLUSTER + 8].copy_from_slice(&(2 * CLUSTER as u64).to_be_bytes());
        image[2 * CLUSTER..2 * CLUSTER + 8]
            .copy_from_slice(&(COPIED | (3 * CLUSTER as u64)).to_be_bytes());
        image[2 * CLUSTER + 8..2 * CLUSTER + 16].copy_from_slice(&1u64.to_be_bytes());
        image[3 * CLUSTER..4 * CLUSTER].fill(9);
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(&vec![7; CLUSTER]).unwrap();
        let compressed = encoder.finish().unwrap();
        let start = 4 * CLUSTER + 3;
        let sectors = (compressed.len() + start % 512).div_ceil(512) as u64;
        let descriptor = COMPRESSED | ((sectors - 1) << 54) | start as u64;
        image[2 * CLUSTER + 16..2 * CLUSTER + 24].copy_from_slice(&descriptor.to_be_bytes());
        image[start..start + compressed.len()].copy_from_slice(&compressed);

        let mut disk = Cursor::new(vec![0; CLUSTER * 3]);
        expand(Cursor::new(&image), &mut disk, &AtomicBool::new(false)).unwrap();
        let expanded = disk.into_inner();
        assert!(expanded[..CLUSTER].iter().all(|&byte| byte == 9));
        assert!(expanded[CLUSTER..2 * CLUSTER].iter().all(|&byte| byte == 0));
        assert!(expanded[2 * CLUSTER..].iter().all(|&byte| byte == 7));

        image[79] = 1;
        assert!(
            expand(
                Cursor::new(image),
                Cursor::new(Vec::new()),
                &AtomicBool::new(false)
            )
            .is_err()
        );
    }

    #[test]
    #[ignore = "requires the verified Ubuntu image at PHOXAL_TEST_UBUNTU_IMAGE"]
    fn pinned_ubuntu_disk_matches_the_qemu_reference() {
        use std::{fs::File, path::PathBuf};
        let input = PathBuf::from(std::env::var_os("PHOXAL_TEST_UBUNTU_IMAGE").unwrap());
        let cancel = AtomicBool::new(false);
        super::super::verify_base(&input, &cancel).unwrap();
        let output = tempfile::NamedTempFile::new().unwrap();
        output.as_file().set_len(3_758_096_384).unwrap();
        expand(File::open(input).unwrap(), output.as_file(), &cancel).unwrap();
        assert_eq!(
            super::super::checksum(output.path(), &cancel).unwrap(),
            "70c4b0a60310b3a995a359b2a85258590608057f90b81567bbe27ac650aa00f4",
        );
    }
}
