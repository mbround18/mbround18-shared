//! Chunk plans and the streaming CRC (data-model.md).
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_offline::{ChunkPlan, Crc32, OfflineError, crc32_hex};

#[test]
fn chunk_count_rounds_up_and_the_last_chunk_may_be_short() {
    let p = ChunkPlan::new(10, 4).unwrap();
    assert_eq!((p.size, p.chunk_size, p.chunks), (10, 4, 3));
    assert_eq!(p.range(0), Some((0, 4)));
    assert_eq!(p.range(2), Some((8, 10)));
    assert_eq!(p.range(3), None);
    assert_eq!(p.len(2), Some(2));
    let exact = ChunkPlan::new(8, 4).unwrap();
    assert_eq!(exact.chunks, 2);
    assert_eq!(exact.range(1), Some((4, 8)));
}

#[test]
fn empty_files_and_zero_chunk_sizes_are_errors() {
    assert!(matches!(ChunkPlan::new(0, 4), Err(OfflineError::EmptyFile)));
    assert!(matches!(
        ChunkPlan::new(4, 0),
        Err(OfflineError::InvalidConfig(_))
    ));
}

#[test]
fn twenty_gib_in_one_mib_chunks_fits_u32() {
    let p = ChunkPlan::new(20 * 1024 * 1024 * 1024, 1024 * 1024).unwrap();
    assert_eq!(p.chunks, 20 * 1024);
    assert_eq!(p.range(p.chunks - 1).unwrap().1, p.size);
}

#[test]
fn streaming_crc_equals_one_shot_and_hex_is_zero_padded() {
    let data: Vec<u8> = (0..10_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let mut a = Crc32::new();
    a.update(&data);
    let mut b = Crc32::new();
    for part in data.chunks(333) {
        b.update(part);
    }
    assert_eq!(a.finish(), b.finish());
    assert_eq!(crc32_hex(0x1), "00000001");
    assert_eq!(mbr_offline::crc32(b"123456789"), 0xcbf4_3926);
}
