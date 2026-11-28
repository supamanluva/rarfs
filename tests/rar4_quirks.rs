//! Real-world RAR4 quirks seen in the wild that plain `rar` output doesn't
//! produce on its own. Each test builds a normal archive with `rar`, then
//! patches one header byte-for-byte to mimic the quirk and re-seals the
//! header CRC, so unrar would accept the result.

mod common;

const LONG_BLOCK: u16 = 0x8000;

fn payload(n: u32, m: u32) -> Vec<u8> {
    (0..n).map(|i| (i % m) as u8).collect()
}

/// Offset and HEAD_SIZE of the first FILE header (type 0x74) in a RAR4 volume.
fn file_header(bytes: &[u8]) -> (usize, usize) {
    let mut o = 7; // skip the marker block
    loop {
        let t = bytes[o + 2];
        let fl = u16::from_le_bytes([bytes[o + 3], bytes[o + 4]]);
        let hs = u16::from_le_bytes([bytes[o + 5], bytes[o + 6]]) as usize;
        if t == 0x74 {
            return (o, hs);
        }
        let add = if fl & LONG_BLOCK != 0 {
            u32::from_le_bytes(bytes[o + 7..o + 11].try_into().unwrap()) as usize
        } else {
            0
        };
        o += hs + add;
    }
}

/// Recompute a RAR4 header CRC (low 16 bits of CRC32 over the header after
/// the CRC field itself).
fn reseal(bytes: &mut [u8], o: usize, hs: usize) {
    let c = (crc32fast::hash(&bytes[o + 2..o + hs]) & 0xffff) as u16;
    bytes[o..o + 2].copy_from_slice(&c.to_le_bytes());
}

/// Some packers omit LONG_BLOCK on FILE headers.
/// PACK_SIZE is still present there: unrar always reads it for FILE headers.
#[test]
fn file_header_without_long_block_flag() {
    let tmp = tempfile::tempdir().unwrap();
    let pl = payload(80_000, 241);
    let pf = tmp.path().join("payload.bin");
    std::fs::write(&pf, &pl).unwrap();
    let Some(vols) = common::build_rar4(tmp.path(), "nolb", &pf, true, None, false) else {
        eprintln!("SKIP: rar binary not available");
        return;
    };
    let mut bytes = std::fs::read(&vols[0]).unwrap();
    let (o, hs) = file_header(&bytes);
    let fl = u16::from_le_bytes([bytes[o + 3], bytes[o + 4]]);
    assert!(fl & LONG_BLOCK != 0, "fixture should start with LONG_BLOCK set");
    bytes[o + 3..o + 5].copy_from_slice(&(fl & !LONG_BLOCK).to_le_bytes());
    reseal(&mut bytes, o, hs);
    std::fs::write(&vols[0], &bytes).unwrap();

    let members = rarfs::rarhdr::rar4::parse_volume(&vols[0]).unwrap();
    assert_eq!(members.len(), 1);
    let m = &members[0];
    assert_eq!(m.name, "payload.bin");
    assert_eq!(m.unpacked_size, pl.len() as u64);
    let s = &m.segment;
    assert_eq!(&bytes[s.data_offset as usize..(s.data_offset + s.data_len) as usize], &pl[..]);
}
