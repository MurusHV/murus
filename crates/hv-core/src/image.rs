// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Guest image format and load-time validation.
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
//! | 32 | 8 | reserved | must be zero; load offset comes from configuration |
//! | 40 | 8 | reserved | must be zero; entry offset comes from configuration |
//! | 48 | 16 | reserved | must be zero |
//!
//! The 64-byte header is internal to the build tool and the hypervisor; guest
//! code is never aware of it.
//!
//! # Behavior
//!
//! [`validate`] reads a guest image from its staging source in physical
//! memory and checks magic, version, kind, header size, alignment, the maximum
//! payload size, the staging bound, the expected kind, and the CRC-32. Any
//! failure is a configuration error for that VM and startup must be refused as
//! a whole. The validated payload is returned as a physical address and length,
//! so the caller decides when and where to copy it.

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
    /// Header kind does not match the expected kind of the destination.
    KindMismatch,
    /// Header and declared payload extend past the staging source bound.
    BeyondStaging,
}

/// A guest image staging source: physical address, maximum length, expected kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageSource {
    /// Physical base address of the staging buffer.
    pub base: u64,
    /// Maximum number of bytes the staging source may contain.
    pub max_len: u64,
    /// Expected image kind (`IMAGE_KIND_*`).
    pub kind: u16,
}

/// A validated guest image payload location.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    /// Image kind (`IMAGE_KIND_*`).
    pub kind: u16,
    /// Physical address of the payload in the staging source.
    pub payload_addr: u64,
    /// Payload length in bytes.
    pub payload_len: u64,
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
            ImageError::KindMismatch => 0x10B,
            ImageError::BeyondStaging => 0x10C,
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

/// Parsed image header fields after structural validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ImageHeader {
    kind: u16,
    payload_size: u64,
    crc: u32,
}

/// Parses and validates the fixed header, including the expected kind and the
/// staging bound.
fn parse_header(header: &[u8], expected_kind: u16) -> Result<ImageHeader, ImageError> {
    if header.len() < IMAGE_HEADER_SIZE as usize {
        return Err(ImageError::TooSmall);
    }
    if le32(header, 0) != IMAGE_MAGIC {
        return Err(ImageError::BadMagic);
    }
    if le16(header, 4) != IMAGE_VERSION {
        return Err(ImageError::BadVersion);
    }
    let kind = le16(header, 6);
    if kind != IMAGE_KIND_BAREMETAL && kind != IMAGE_KIND_LINUX {
        return Err(ImageError::BadKind);
    }
    if kind != expected_kind {
        return Err(ImageError::KindMismatch);
    }
    if le32(header, 8) != 0 || le32(header, 12) != IMAGE_HEADER_SIZE {
        return Err(ImageError::BadHeader);
    }
    if le32(header, 20) != IMAGE_ALIGN {
        return Err(ImageError::BadAlignment);
    }
    let max_size = le32(header, 24);
    if max_size > IMAGE_MAX_PAYLOAD {
        return Err(ImageError::TooLarge);
    }
    let payload_size = le32(header, 16) as u64;
    if payload_size == 0 {
        return Err(ImageError::Empty);
    }
    if payload_size > max_size as u64 || payload_size > IMAGE_MAX_PAYLOAD as u64 {
        return Err(ImageError::TooLarge);
    }
    // Reserved bytes [32..64] must be zero. Load and entry offsets are
    // configuration-only; keeping them out of the image header avoids a
    // second source of truth.
    if header[32..64].iter().any(|&b| b != 0) {
        return Err(ImageError::BadHeader);
    }
    Ok(ImageHeader {
        kind,
        payload_size,
        crc: le32(header, 28),
    })
}

/// Validates a guest image in a byte slice.
///
/// Used by the host unit tests in this module (valid image, bad magic,
/// truncated, CRC mismatch); not part of the EL2 run-time API.
///
/// # Panics
///
/// Does not panic; all invalid inputs return `Err`.
#[cfg(test)]
fn validate_bytes(bytes: &[u8], expected_kind: u16, limit: u64) -> Result<ImageInfo, ImageError> {
    if bytes.len() < IMAGE_HEADER_SIZE as usize {
        return Err(ImageError::TooSmall);
    }
    let hdr = parse_header(&bytes[..IMAGE_HEADER_SIZE as usize], expected_kind)?;
    let end = (IMAGE_HEADER_SIZE as u64)
        .checked_add(hdr.payload_size)
        .ok_or(ImageError::Truncated)?;
    if end > bytes.len() as u64 {
        return Err(ImageError::Truncated);
    }
    if end > limit {
        return Err(ImageError::BeyondStaging);
    }
    let payload = &bytes[IMAGE_HEADER_SIZE as usize..end as usize];
    if crc32(payload) != hdr.crc {
        return Err(ImageError::CrcMismatch);
    }
    Ok(ImageInfo {
        kind: hdr.kind,
        payload_addr: IMAGE_HEADER_SIZE as u64,
        payload_len: hdr.payload_size,
    })
}

/// Reads and validates a guest image from its staging source in physical
/// memory.
///
/// # Safety
///
/// `source.base..source.base + source.max_len` must be readable EL2 memory
/// that the trusted platform preloaded and that no guest can modify.
///
/// # Examples
///
/// No runnable example: exercised by the host unit tests through
/// [`validate_bytes`] and by the boot scenarios through the real staging path.
///
/// # Panics
///
/// Does not panic; all invalid inputs return `Err`.
pub unsafe fn validate(source: &ImageSource) -> Result<ImageInfo, ImageError> {
    if source.max_len < IMAGE_HEADER_SIZE as u64 {
        return Err(ImageError::TooSmall);
    }
    // SAFETY: the caller guarantees that the staging source is readable EL2
    // memory of at least `source.max_len` bytes.
    let header = unsafe {
        core::slice::from_raw_parts(source.base as *const u8, IMAGE_HEADER_SIZE as usize)
    };
    let hdr = parse_header(header, source.kind)?;
    let end = (IMAGE_HEADER_SIZE as u64)
        .checked_add(hdr.payload_size)
        .ok_or(ImageError::Truncated)?;
    if end > source.max_len {
        return Err(ImageError::BeyondStaging);
    }
    let payload_addr = source
        .base
        .checked_add(IMAGE_HEADER_SIZE as u64)
        .ok_or(ImageError::Truncated)?;
    // SAFETY: the header plus payload fits `max_len` and the caller guarantees
    // the staging source is readable EL2 memory.
    let payload = unsafe {
        core::slice::from_raw_parts(payload_addr as *const u8, hdr.payload_size as usize)
    };
    if crc32(payload) != hdr.crc {
        return Err(ImageError::CrcMismatch);
    }
    Ok(ImageInfo {
        kind: hdr.kind,
        payload_addr,
        payload_len: hdr.payload_size,
    })
}

/// Builds the 64-byte image header for `payload` into `out`.
///
/// Used by the platform build script (`crates/platform-qemu-virt/build.rs`) to
/// wrap guest payloads; the runtime only parses headers. Returns the number of
/// bytes written (64). Load and entry offsets are not part of the format: they
/// come only from configuration.
///
/// # Examples
///
/// No runnable example: host build tool API, covered by the config tool's
/// unit tests.
///
/// # Panics
///
/// Panics if `out` is shorter than 64 bytes.
pub fn write_header(out: &mut [u8], kind: u16, payload_size: u32, crc: u32) -> usize {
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
    IMAGE_HEADER_SIZE as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(kind: u16, payload: &[u8]) -> Vec<u8> {
        let mut image = vec![0u8; IMAGE_HEADER_SIZE as usize + payload.len()];
        write_header(&mut image, kind, payload.len() as u32, crc32(payload));
        image[IMAGE_HEADER_SIZE as usize..].copy_from_slice(payload);
        image
    }

    fn check(bytes: &[u8], kind: u16) -> Result<ImageInfo, ImageError> {
        validate_bytes(bytes, kind, bytes.len() as u64)
    }

    #[test]
    fn crc32_known_vectors() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn validates_well_formed_image() {
        let image = build(IMAGE_KIND_BAREMETAL, b"hello");
        let info = check(&image, IMAGE_KIND_BAREMETAL).unwrap();
        assert_eq!(info.kind, IMAGE_KIND_BAREMETAL);
        assert_eq!(info.payload_addr, IMAGE_HEADER_SIZE as u64);
        assert_eq!(info.payload_len, 5);
    }

    #[test]
    fn rejects_nonzero_reserved_offset_fields() {
        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"hello");
        bytes[32] = 1;
        assert_eq!(
            check(&bytes, IMAGE_KIND_BAREMETAL),
            Err(ImageError::BadHeader)
        );

        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"hello");
        bytes[47] = 1;
        assert_eq!(
            check(&bytes, IMAGE_KIND_BAREMETAL),
            Err(ImageError::BadHeader)
        );
    }

    #[test]
    fn rejects_bad_magic() {
        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"hello");
        bytes[0] = 0;
        assert_eq!(
            check(&bytes, IMAGE_KIND_BAREMETAL),
            Err(ImageError::BadMagic)
        );
    }

    #[test]
    fn rejects_bad_crc() {
        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"hello");
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert_eq!(
            check(&bytes, IMAGE_KIND_BAREMETAL),
            Err(ImageError::CrcMismatch)
        );
    }

    #[test]
    fn rejects_truncated() {
        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"hello");
        bytes.truncate(bytes.len() - 1);
        assert_eq!(
            check(&bytes, IMAGE_KIND_BAREMETAL),
            Err(ImageError::Truncated)
        );
    }

    #[test]
    fn rejects_short_and_empty() {
        let bytes = build(IMAGE_KIND_BAREMETAL, b"");
        assert_eq!(check(&bytes, IMAGE_KIND_BAREMETAL), Err(ImageError::Empty));
        assert_eq!(
            check(&[0u8; 16], IMAGE_KIND_BAREMETAL),
            Err(ImageError::TooSmall)
        );
    }

    #[test]
    fn rejects_bad_version_kind_alignment() {
        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"x");
        bytes[4] = 2;
        assert_eq!(
            check(&bytes, IMAGE_KIND_BAREMETAL),
            Err(ImageError::BadVersion)
        );

        let bytes = build(9, b"x");
        assert_eq!(check(&bytes, 9), Err(ImageError::BadKind));

        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"x");
        bytes[21] = 0;
        assert_eq!(
            check(&bytes, IMAGE_KIND_BAREMETAL),
            Err(ImageError::BadAlignment)
        );
    }

    #[test]
    fn rejects_kind_mismatch() {
        let bytes = build(IMAGE_KIND_BAREMETAL, b"x");
        assert_eq!(
            check(&bytes, IMAGE_KIND_LINUX),
            Err(ImageError::KindMismatch)
        );
    }

    #[test]
    fn rejects_payload_beyond_staging() {
        let bytes = build(IMAGE_KIND_BAREMETAL, b"hello");
        let limit = (IMAGE_HEADER_SIZE as u64) + 4;
        assert_eq!(
            validate_bytes(&bytes, IMAGE_KIND_BAREMETAL, limit),
            Err(ImageError::BeyondStaging)
        );
    }

    #[test]
    fn rejects_payload_over_max() {
        let mut bytes = build(IMAGE_KIND_BAREMETAL, b"hello");
        bytes[16..20].copy_from_slice(&(IMAGE_MAX_PAYLOAD + 1).to_le_bytes());
        assert_eq!(
            check(&bytes, IMAGE_KIND_BAREMETAL),
            Err(ImageError::TooLarge)
        );
    }
}
