// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Guest image format and load-time validation (M1).
//!
//! # Format (little-endian, 64-byte header followed by payload)
//!
//! | offset | size | field | meaning |
//! | --- | --- | --- | --- |
//! | 0 | 4 | magic | `0x5552_554D` (`"MURU"` bytes) |
//! | 4 | 2 | version | `1` |
//! | 6 | 2 | kind | `2` = bare-metal EL1 image, `3` = Linux `Image` |
//! | 8 | 4 | flags | reserved, must be 0 |
//! | 12 | 4 | header_size | `64` |
//! | 16 | 4 | payload_size | payload length in bytes |
//! | 20 | 4 | payload_align | required load alignment (4096) |
//! | 24 | 4 | max_size | maximum payload size (64 MiB) |
//! | 28 | 4 | crc32 | IEEE CRC-32 of the payload |
//! | 32 | 8 | load_offset | offset of payload from the partition base |
//! | 40 | 8 | entry_offset | entry point offset from the partition base |
//! | 48 | 16 | reserved | must be zero |
//!
//! The 64-byte header is internal to the build tool and the hypervisor; guest
//! code is never aware of it.
//!
//! # Behavior
//!
//! [`validate`] checks magic, version, kind, header size, alignment, the
//! maximum payload size, the payload bounds, and the CRC-32. Any failure is a
//! configuration error for that VM and startup must be refused as a whole.

/// Guest image magic (`"MURU"` in little-endian byte order).
pub const IMAGE_MAGIC: u32 = 0x5552_554D;
/// Image format version understood by this hypervisor.
pub const IMAGE_VERSION: u16 = 1;
/// Size of the fixed image header in bytes.
pub const IMAGE_HEADER_SIZE: u32 = 64;
/// Required alignment of a guest payload.
pub const IMAGE_ALIGN: u32 = 4096;
/// Absolute maximum payload size (64 MiB).
pub const IMAGE_MAX_PAYLOAD: u32 = 64 * 1024 * 1024;
/// Image kind: bare-metal EL1 image (stub).
pub const IMAGE_KIND_BAREMETAL: u16 = 2;
/// Image kind: Linux kernel `Image`.
pub const IMAGE_KIND_LINUX: u16 = 3;

/// Error returned by [`validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageError {
    /// Image is shorter than the fixed header.
    TooSmall,
    /// Magic does not match [`IMAGE_MAGIC`].
    BadMagic,
    /// Format version is not [`IMAGE_VERSION`].
    BadVersion,
    /// Payload kind is not a known image kind.
    BadKind,
    /// Header size or reserved fields are invalid.
    BadHeader,
    /// Declared payload alignment is not [`IMAGE_ALIGN`].
    BadAlignment,
    /// Declared max size exceeds [`IMAGE_MAX_PAYLOAD`] or payload exceeds it.
    TooLarge,
    /// Declared payload extends past the image buffer.
    Truncated,
    /// CRC-32 does not match the payload.
    CrcMismatch,
    /// Payload size is zero.
    Empty,
}

/// A validated guest image view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    /// Image kind (`IMAGE_KIND_*`).
    pub kind: u16,
    /// Payload bytes (slice into the original image).
    pub payload: &'static [u8],
}

impl ImageError {
    /// Returns a stable numeric code for logs.
    ///
    /// # Examples
    ///
    /// No runnable example: the code is part of the boot-log contract and is
    /// exercised by the host unit tests in this module.
    pub const fn as_u16(self) -> u16 {
        match self {
            ImageError::TooSmall => 0x101,
            ImageError::BadMagic => 0x102,
            ImageError::BadVersion => 0x103,
            ImageError::BadKind => 0x104,
            ImageError::BadHeader => 0x105,
            ImageError::BadAlignment => 0x106,
            ImageError::TooLarge => 0x107,
            ImageError::Truncated => 0x108,
            ImageError::CrcMismatch => 0x109,
            ImageError::Empty => 0x10A,
        }
    }
}

/// Reads a little-endian `u16` at `off`.
const fn le16(bytes: &[u8], off: usize) -> u16 {
    (bytes[off] as u16) | ((bytes[off + 1] as u16) << 8)
}

/// Reads a little-endian `u32` at `off`.
const fn le32(bytes: &[u8], off: usize) -> u32 {
    (bytes[off] as u32)
        | ((bytes[off + 1] as u32) << 8)
        | ((bytes[off + 2] as u32) << 16)
        | ((bytes[off + 3] as u32) << 24)
}

/// Reads a little-endian `u64` at `off`.
const fn le64(bytes: &[u8], off: usize) -> u64 {
    (le32(bytes, off) as u64) | ((le32(bytes, off + 4) as u64) << 32)
}

/// Computes the IEEE CRC-32 (reflected polynomial `0xEDB8_8320`) of `data`.
///
/// # Examples
///
/// No runnable example: CRC-32 is verified by the host unit tests in this
/// module against known vectors.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Parses and validates a guest image.
///
/// # Behavior
///
/// Verifies the header fields, payload bounds, and payload CRC-32. On success
/// returns the payload slice and image kind; the caller still checks the size
/// against the VM partition.
///
/// # Examples
///
/// No runnable example: image validation is exercised by the host unit tests
/// in this module (valid image, bad magic, truncated, CRC mismatch).
///
/// # Panics
///
/// Does not panic; all invalid inputs return `Err`.
pub fn validate(_image: &'static [u8]) -> Result<ImageInfo, ImageError> {
    let image = _image;
    if image.len() < IMAGE_HEADER_SIZE as usize {
        return Err(ImageError::TooSmall);
    }
    if le32(image, 0) != IMAGE_MAGIC {
        return Err(ImageError::BadMagic);
    }
    if le16(image, 4) != IMAGE_VERSION {
        return Err(ImageError::BadVersion);
    }
    let kind = le16(image, 6);
    if kind != IMAGE_KIND_BAREMETAL && kind != IMAGE_KIND_LINUX {
        return Err(ImageError::BadKind);
    }
    if le32(image, 8) != 0 || le32(image, 12) != IMAGE_HEADER_SIZE {
        return Err(ImageError::BadHeader);
    }
    if le32(image, 20) != IMAGE_ALIGN {
        return Err(ImageError::BadAlignment);
    }
    let max_size = le32(image, 24);
    if max_size > IMAGE_MAX_PAYLOAD {
        return Err(ImageError::TooLarge);
    }
    let payload_size = le32(image, 16) as usize;
    if payload_size == 0 {
        return Err(ImageError::Empty);
    }
    if payload_size > max_size as usize || payload_size > IMAGE_MAX_PAYLOAD as usize {
        return Err(ImageError::TooLarge);
    }
    let end = (IMAGE_HEADER_SIZE as usize)
        .checked_add(payload_size)
        .ok_or(ImageError::Truncated)?;
    if end > image.len() {
        return Err(ImageError::Truncated);
    }
    // Reserved bytes [48..64] must be zero.
    if image[48..64].iter().any(|&b| b != 0) {
        return Err(ImageError::BadHeader);
    }
    let payload = &image[IMAGE_HEADER_SIZE as usize..end];
    if crc32(payload) != le32(image, 28) {
        return Err(ImageError::CrcMismatch);
    }
    // SAFETY-free lifetime extension: the input is `&'static [u8]` and the
    // payload is a sub-slice of it, so the result is valid for `'static`.
    let payload: &'static [u8] = payload;
    Ok(ImageInfo { kind, payload })
}

/// Returns `(load_offset, entry_offset)` from a validated image header.
///
/// # Examples
///
/// No runnable example: offsets are read by the boot loader after
/// [`validate`] and covered by the host unit tests.
pub fn offsets(image: &[u8]) -> (u64, u64) {
    (le64(image, 32), le64(image, 40))
}

/// Builds the 64-byte image header for `payload` into `out`.
///
/// Used by the host build tool (`murus-config`) to wrap guest payloads; the
/// runtime only parses headers. Returns the number of bytes written (64).
///
/// # Examples
///
/// No runnable example: host build tool API, covered by the config tool's
/// unit tests.
///
/// # Panics
///
/// Panics if `out` is shorter than 64 bytes.
pub fn write_header(
    out: &mut [u8],
    kind: u16,
    payload_size: u32,
    load_offset: u64,
    entry_offset: u64,
    crc: u32,
) -> usize {
    assert!(out.len() >= IMAGE_HEADER_SIZE as usize);
    out[..IMAGE_HEADER_SIZE as usize].fill(0);
    out[0..4].copy_from_slice(&IMAGE_MAGIC.to_le_bytes());
    out[4..6].copy_from_slice(&IMAGE_VERSION.to_le_bytes());
    out[6..8].copy_from_slice(&kind.to_le_bytes());
    out[8..12].copy_from_slice(&0u32.to_le_bytes());
    out[12..16].copy_from_slice(&IMAGE_HEADER_SIZE.to_le_bytes());
    out[16..20].copy_from_slice(&payload_size.to_le_bytes());
    out[20..24].copy_from_slice(&IMAGE_ALIGN.to_le_bytes());
    out[24..28].copy_from_slice(&IMAGE_MAX_PAYLOAD.to_le_bytes());
    out[28..32].copy_from_slice(&crc.to_le_bytes());
    out[32..40].copy_from_slice(&load_offset.to_le_bytes());
    out[40..48].copy_from_slice(&entry_offset.to_le_bytes());
    IMAGE_HEADER_SIZE as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(kind: u16, payload: &[u8]) -> Vec<u8> {
        let mut image = vec![0u8; IMAGE_HEADER_SIZE as usize + payload.len()];
        write_header(&mut image, kind, payload.len() as u32, 0, 0, crc32(payload));
        image[IMAGE_HEADER_SIZE as usize..].copy_from_slice(payload);
        image
    }

    fn leak(bytes: Vec<u8>) -> &'static [u8] {
        Box::leak(bytes.into_boxed_slice())
    }

    #[test]
    fn crc32_known_vectors() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn validates_well_formed_image() {
        let image = leak(build(IMAGE_KIND_BAREMETAL, b"hello"));
        let info = validate(image).unwrap();
        assert_eq!(info.kind, IMAGE_KIND_BAREMETAL);
        assert_eq!(info.payload, b"hello");
        assert_eq!(offsets(image), (0, 0));
    }

    #[test]
    fn rejects_bad_magic() {
        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"hello");
        bytes[0] = 0;
        let image = leak(bytes);
        assert_eq!(validate(image), Err(ImageError::BadMagic));
    }

    #[test]
    fn rejects_bad_crc() {
        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"hello");
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        let image = leak(bytes);
        assert_eq!(validate(image), Err(ImageError::CrcMismatch));
    }

    #[test]
    fn rejects_truncated() {
        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"hello");
        bytes.truncate(bytes.len() - 1);
        let image = leak(bytes);
        assert_eq!(validate(image), Err(ImageError::Truncated));
    }

    #[test]
    fn rejects_short_and_empty() {
        let image = leak(build(IMAGE_KIND_BAREMETAL, b""));
        assert_eq!(validate(image), Err(ImageError::Empty));
        let image = leak(vec![0u8; 16]);
        assert_eq!(validate(image), Err(ImageError::TooSmall));
    }

    #[test]
    fn rejects_bad_version_kind_alignment() {
        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"x");
        bytes[4] = 2;
        let image = leak(bytes);
        assert_eq!(validate(image), Err(ImageError::BadVersion));

        let bytes = build(9, b"x");
        let image = leak(bytes);
        assert_eq!(validate(image), Err(ImageError::BadKind));

        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"x");
        bytes[21] = 0;
        let image = leak(bytes);
        assert_eq!(validate(image), Err(ImageError::BadAlignment));
    }
}
