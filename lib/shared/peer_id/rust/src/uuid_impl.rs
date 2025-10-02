/*
 * Copyright (C) 2025 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

use crate::sys;
use core::num::ParseIntError;
use zerocopy::{FromBytes as _, Immutable, IntoBytes};

/// Trusty APP UUID
#[derive(Clone, Eq, IntoBytes, Immutable, PartialEq)]
pub struct Uuid(pub sys::uuid);

#[derive(Debug)]
pub struct UuidFromBytesError {
    actual: usize,
}

#[derive(Debug)]
pub enum UuidFromStrError {
    NotAscii,
    WrongLength(usize),
    ExpectedHyphen(usize, char),
    TooManyElements(usize),
    MissingElement,
    ParseIntError(ParseIntError),
    OddHexStringSize(usize),
}

impl Uuid {
    pub const UUID_BYTE_LEN: usize = core::mem::size_of::<sys::uuid>();
    // UUID_STR_SIZE is a u32, conversion to usize is correct on our targeted architectures
    // Subtracting 1 from UUID_STR_SIZE because we don't need the null terminator on the RUST
    // implementation.
    const UUID_STR_LEN: usize = (sys::UUID_STR_SIZE as usize) - 1;
    const HYPHEN_SKIP_POS: [usize; 4] = [8, 4, 4, 4];
    const CLOCK_SEQ_AND_NODE_NUM_BYTES: usize = 8;

    pub const fn new(
        time_low: u32,
        time_mid: u16,
        time_hi_and_version: u16,
        clock_seq_and_node: [u8; 8],
    ) -> Self {
        Uuid(sys::uuid { time_low, time_mid, time_hi_and_version, clock_seq_and_node })
    }

    pub fn from_bytes(bytes: &[u8; Self::UUID_BYTE_LEN]) -> Self {
        Self::try_from_bytes(bytes).expect(
            "`bytes` defined to have the exact same size size as `sys::uuid`, so this can't fail.",
        )
    }

    pub fn try_from_bytes(bytes: &[u8]) -> Result<Self, UuidFromBytesError> {
        match sys::uuid::read_from_bytes(bytes) {
            Ok(uuid) => Ok(Uuid(uuid)),
            Err(_) => Err(UuidFromBytesError { actual: bytes.len() }),
        }
    }

    pub fn c_repr(self) -> sys::uuid {
        self.0
    }

    pub fn as_ptr(&self) -> *const sys::uuid {
        &self.0
    }

    pub fn as_mut_ptr(&mut self) -> *mut sys::uuid {
        &mut self.0
    }

    pub fn new_from_string(uuid_str: &str) -> Result<Self, UuidFromStrError> {
        // Helper function that first tries to convert the `uuid_element` bytes into a string and
        // then uses the provided `conversion_fn` to try to convert it into an integer, interpreting
        // the string as a hex number
        fn convert_uuid_element<T>(
            uuid_element: Option<&str>,
            conversion_fn: fn(&str, u32) -> core::result::Result<T, ParseIntError>,
        ) -> Result<T, UuidFromStrError> {
            let uuid_element = uuid_element.ok_or(UuidFromStrError::MissingElement)?;
            conversion_fn(uuid_element, 16).map_err(UuidFromStrError::ParseIntError)
        }
        // Splitting a string into chunks using only std Rust facilities is not stable yet, so
        // providing a function for `Uuid` usage until it is stabilized.
        fn split_convert_string_byte_chunks(
            string_to_split: &str,
            result_buffer: &mut [u8],
        ) -> Result<(), UuidFromStrError> {
            // Because our input is in hexadecimal format, to get a byte we need a string of size 2.
            let chunk_size = 2;
            if (string_to_split.len() % chunk_size) != 0 {
                return Err(UuidFromStrError::OddHexStringSize(string_to_split.len()));
            }
            let mut chunk;
            let mut remainder = string_to_split;
            for result_byte in &mut result_buffer[0..(string_to_split.len() / chunk_size)] {
                (chunk, remainder) = remainder.split_at(chunk_size);
                let converted_byte = convert_uuid_element(Some(chunk), u8::from_str_radix)?;
                *result_byte = converted_byte;
            }
            Ok(())
        }
        // checking first that provided string is ASCII, so we can later split clock_seq_and_node in
        // byte chunks.
        if !uuid_str.is_ascii() {
            return Err(UuidFromStrError::NotAscii);
        }
        // Check that string has the correct length
        if uuid_str.len() != Self::UUID_STR_LEN {
            return Err(UuidFromStrError::WrongLength(uuid_str.len()));
        }
        // Check that hyphens are in the correct positions.
        let mut uuid_chr_itr = uuid_str.chars();
        let mut total_skipped = 0;
        for skip_pos in Self::HYPHEN_SKIP_POS {
            let curr = uuid_chr_itr.nth(skip_pos);
            total_skipped += skip_pos;
            if curr != Some('-') {
                return Err(UuidFromStrError::ExpectedHyphen(
                    total_skipped,
                    curr.expect(
                        "Can't be past end of string because sum(HYPHEN_SKIP_POS) < UUID_STR_LEN",
                    ),
                ));
            }
        }
        // Splitting by the hyphens and checking that we do not end up with more elements than
        // expected. This checks that we didn't have some unexpected hyphens in the middle of the
        // string. This, along with the previous 2 checks should also check that all the elements
        // have the correct number of digits.
        let uuid_elements = uuid_str.split('-');
        let element_count = uuid_elements.count();
        if element_count != 5 {
            return Err(UuidFromStrError::TooManyElements(element_count));
        }
        // Separating uuid at the '-' now that we know that the string is of the correct length and
        // has the expected number of hyphens.
        let mut uuid_elements = uuid_str.split('-');
        // Contrary to RFC 4122, the Trusty UUID string format uses Litte Endian order for these
        // elements, so we can parse them with `from_str_radix`.
        let time_low = convert_uuid_element(uuid_elements.next(), u32::from_str_radix)?;
        let time_mid = convert_uuid_element(uuid_elements.next(), u16::from_str_radix)?;
        let time_hi_and_version = convert_uuid_element(uuid_elements.next(), u16::from_str_radix)?;

        // The last 8 bytes are split in 2 elements. The Trusty UUID string format prints both of
        // these elements in Big Endian order (same as RFC 4122 for these elements), so we're just
        // going to concatenate the individual byte chunks of the 2 elements.
        let mut clock_seq_and_node = [0u8; Self::CLOCK_SEQ_AND_NODE_NUM_BYTES];
        let clock_seq = uuid_elements.next().ok_or(UuidFromStrError::MissingElement)?;
        // clock_seq contains the first 2 bytes
        split_convert_string_byte_chunks(clock_seq, &mut clock_seq_and_node[..2])?;
        let node = uuid_elements.next().ok_or(UuidFromStrError::MissingElement)?;
        // node contains the remaining 6 bytes
        split_convert_string_byte_chunks(node, &mut clock_seq_and_node[2..])?;
        Ok(Self::new(time_low, time_mid, time_hi_and_version, clock_seq_and_node))
    }
}

impl core::fmt::Debug for Uuid {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-",
            self.0.time_low, self.0.time_mid, self.0.time_hi_and_version
        )?;
        for (idx, b) in self.0.clock_seq_and_node.iter().enumerate() {
            write!(f, "{b:02x}")?;
            if idx == 1 {
                write!(f, "-")?;
            }
        }
        Ok(())
    }
}

impl From<sys::uuid> for Uuid {
    fn from(uuid: sys::uuid) -> Self {
        Self(uuid)
    }
}

impl core::convert::AsRef<sys::uuid> for Uuid {
    fn as_ref(&self) -> &sys::uuid {
        &self.0
    }
}

impl core::fmt::Display for Uuid {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl core::fmt::Display for UuidFromBytesError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "UUID bytes had wrong length expected: {} actual: {}",
            Uuid::UUID_BYTE_LEN,
            self.actual
        )
    }
}

impl core::fmt::Display for UuidFromStrError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotAscii => "UUID string not ascii".fmt(f),
            Self::WrongLength(actual) => write!(
                f,
                "UUID string wrong length; expected: {} actual: {}",
                Uuid::UUID_STR_LEN,
                actual
            ),
            Self::ExpectedHyphen(pos, found) => write!(
                f,
                "When converting UUID string at position {pos} expected `-`, found `{found}`"
            ),
            Self::TooManyElements(elems) => write!(
                f,
                "UUID string had too many hyphen-separated elements; expected: {} actual: {}",
                Uuid::HYPHEN_SKIP_POS.len() + 1,
                elems
            ),
            // Should be unreachable; we check that there are exactly 4 hyphens
            Self::MissingElement => "UUID string missing element".fmt(f),
            Self::ParseIntError(e) => write!(f, "UUID string element parsing failed: {e}"),
            Self::OddHexStringSize(actual) => {
                write!(f, "UUID hex string had odd number of characters: {actual}")
            }
        }
    }
}

impl sys::uuid {
    /// Gets a reference to a UUID identifying the kernel.
    pub fn kernel() -> &'static Self {
        // SAFETY: This is a bindgen-generated static which is known to be constant
        unsafe { &crate::sys::kernel_uuid }
    }

    /// Gets a reference to a zero-initialized UUID.
    pub fn zero() -> &'static Self {
        // SAFETY: This is a bindgen-generated static which is known to be constant
        unsafe { &crate::sys::zero_uuid }
    }
}
