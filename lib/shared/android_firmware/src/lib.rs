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

//! Common library for working with data from /firmware/android FDT nodes.

#![no_std]

use core::ffi::CStr;
#[cfg(feature = "from_fdt")]
use libfdt::FdtNode;
#[cfg(feature = "from_fdt")]
use log::{debug, warn};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Could not convert from payload data to CStr
    FailedCStrConversion(core::ffi::FromBytesWithNulError),
    /// The given data is larger than the configured max payload size
    PayloadTooLarge { size: usize, max: usize },
    /// The given node was not compatible with android,firmware
    NodeNotCompatible,
}

impl From<core::ffi::FromBytesWithNulError> for Error {
    fn from(e: core::ffi::FromBytesWithNulError) -> Self {
        Error::FailedCStrConversion(e)
    }
}

// This should be more than sufficient to hold the hex representation of 2 SHA512 digests
// and a couple of other small strings. vmm_obj_service is going to share a full page
// to share this into user space anyways.
const MAX_PAYLOAD_SIZE: usize = 512;

/// Header for `AndroidFirmwareInfo`.
///
/// Offsets are given as the number of bytes from the start of the packet.
#[derive(Debug, IntoBytes, FromBytes, Immutable, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Header {
    payload_size: usize,
    verified_boot_state_offset: usize,
    vbmeta_digest_offset: usize,
    vbmeta_public_key_digest_offset: usize,
}

/// A zero-copy enabled representation of data in the /firmware/android fdt node.
/// This enables the underlying memory to be shared between the trusty kernel
/// and user space.
///
/// `payload` is a variable length slice of encoded bytes that are interpreted
/// based on the offset in `header`. They are encoded in the same order
/// as the offset fields appear in the `Header` struct (device_state is first but we
/// don't need an offset for that since it's the start of the payload)
///
/// This struct is expected to be constructed with `AndroidFirmwareInfo::try_from_fdt_node` in
/// the kernel and reconstructed in user space with a zerocopy::FromBytes trait method like
/// `AndroidFirmwareInfo::ref_from_bytes`.
#[derive(IntoBytes, FromBytes, Immutable, KnownLayout, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct AndroidFirmwareInfo {
    header: Header,
    payload: [u8; MAX_PAYLOAD_SIZE],
}

impl AndroidFirmwareInfo {
    /// Construct a new empty AndroidFirmwareInfo
    pub fn new_empty() -> Self {
        AndroidFirmwareInfo { header: Header::default(), payload: [0u8; MAX_PAYLOAD_SIZE] }
    }

    /// Construct a new AndroidFirmwareInfo from existing data.
    /// Copies all input data into an internal buffer.
    pub fn try_new(
        device_state: &[u8],
        verified_boot_state: &[u8],
        vbmeta_digest: &[u8],
        vbmeta_public_key_digest: &[u8],
    ) -> Result<Self, Error> {
        let payload_size = device_state.len()
            + verified_boot_state.len()
            + vbmeta_digest.len()
            + vbmeta_public_key_digest.len();

        if payload_size > MAX_PAYLOAD_SIZE {
            return Err(Error::PayloadTooLarge { size: payload_size, max: MAX_PAYLOAD_SIZE });
        }

        let header = Header {
            payload_size,
            verified_boot_state_offset: device_state.len(),
            vbmeta_digest_offset: device_state.len() + verified_boot_state.len(),
            vbmeta_public_key_digest_offset: device_state.len()
                + verified_boot_state.len()
                + vbmeta_digest.len(),
        };

        let mut payload = [0u8; MAX_PAYLOAD_SIZE];
        payload[0..header.verified_boot_state_offset].copy_from_slice(device_state);

        payload[header.verified_boot_state_offset..header.vbmeta_digest_offset]
            .copy_from_slice(verified_boot_state);
        payload[header.vbmeta_digest_offset..header.vbmeta_public_key_digest_offset]
            .copy_from_slice(vbmeta_digest);
        payload[header.vbmeta_public_key_digest_offset..header.payload_size]
            .copy_from_slice(vbmeta_public_key_digest);

        Ok(AndroidFirmwareInfo { header, payload })
    }

    /// Create an AndroidFirmwareInfo from an fdt node
    /// conforming to compatible: "android,firmware".
    /// This function creates a copy of the data from the fdt node.
    #[cfg(feature = "from_fdt")]
    pub fn try_from_fdt_node(node: &FdtNode) -> Result<Self, Error> {
        if node
            .getprop_str(c"compatible")
            .unwrap_or_default()
            .is_none_or(|c| c != c"android,firmware")
        {
            return Err(Error::NodeNotCompatible);
        }

        let device_state = try_getprop_str_as_bytes(node, c"host.vbmeta.device_state");
        let verified_boot_state = try_getprop_str_as_bytes(node, c"host.verifiedbootstate");
        let vbmeta_digest = try_getprop_str_as_bytes(node, c"host.vbmeta.digest");
        let vbmeta_public_key_digest =
            try_getprop_str_as_bytes(node, c"host.vbmeta.public_key_digest");

        Self::try_new(device_state, verified_boot_state, vbmeta_digest, vbmeta_public_key_digest)
    }

    pub fn device_state(&self) -> Result<Option<&CStr>, Error> {
        self.payload_slice_to_maybe_c_str(0, self.header.verified_boot_state_offset)
    }

    pub fn verified_boot_state(&self) -> Result<Option<&CStr>, Error> {
        self.payload_slice_to_maybe_c_str(
            self.header.verified_boot_state_offset,
            self.header.vbmeta_digest_offset,
        )
    }

    pub fn vbmeta_digest(&self) -> Result<Option<&CStr>, Error> {
        self.payload_slice_to_maybe_c_str(
            self.header.vbmeta_digest_offset,
            self.header.vbmeta_public_key_digest_offset,
        )
    }

    pub fn vbmeta_public_key_digest(&self) -> Result<Option<&CStr>, Error> {
        self.payload_slice_to_maybe_c_str(
            self.header.vbmeta_public_key_digest_offset,
            self.header.payload_size,
        )
    }

    fn payload_slice_to_maybe_c_str(
        &self,
        begin_inclusive: usize,
        end_exclusive: usize,
    ) -> Result<Option<&CStr>, Error> {
        assert!(begin_inclusive <= end_exclusive);
        assert!(end_exclusive <= self.header.payload_size);

        if begin_inclusive == end_exclusive {
            Ok(None)
        } else {
            Ok(Some(CStr::from_bytes_with_nul(&self.payload[begin_inclusive..end_exclusive])?))
        }
    }
}

/// A helper to get the bytes of a CStr property from a node,
/// but swallow missing properties and any errors and return empty data instead.
#[cfg(feature = "from_fdt")]
fn try_getprop_str_as_bytes<'a>(node: &'a FdtNode, prop: &'a CStr) -> &'a [u8] {
    match node.getprop_str(prop) {
        Ok(s) => {
            let val = if let Some(s) = s { s.to_bytes_with_nul() } else { &[] };
            debug!("AndroidFirmwareInfo prop: {prop:?} has value: {val:?}");
            val
        }
        Err(_) => {
            warn!(
                "Failed to get prop {prop:?} from /firmware/android . Continuing with empty data."
            );
            &[]
        }
    }
}

// Note that these tests are run from user space and so can't use `feature = "from_fdt"`
#[cfg(test)]
mod tests {
    use super::*;
    use test::{assert_eq, assert_ok};

    const TEST_DEVICE_STATE: &CStr = c"unlocked";
    const TEST_VERIFIED_BOOT_STATE: &CStr = c"orange";
    const TEST_VBMETA_DIGEST: &CStr = c"111111111111111111111111111111111";
    const TEST_PK_DIGEST: &CStr = c"1111111111111111111111111111111111 \
            1111111111111111111111111111111";

    test::init!();

    #[test]
    fn test_serde() {
        let af1 = assert_ok!(AndroidFirmwareInfo::try_new(
            TEST_DEVICE_STATE.to_bytes_with_nul(),
            TEST_VERIFIED_BOOT_STATE.to_bytes_with_nul(),
            TEST_VBMETA_DIGEST.to_bytes_with_nul(),
            TEST_PK_DIGEST.to_bytes_with_nul(),
        ));
        let af2 = assert_ok!(AndroidFirmwareInfo::ref_from_bytes(af1.as_bytes()));
        assert_eq!(&af1, af2);
    }

    #[test]
    fn test_serde_empty() {
        let af1 = AndroidFirmwareInfo::new_empty();
        let af2 = assert_ok!(AndroidFirmwareInfo::ref_from_bytes(af1.as_bytes()));
        assert_eq!(&af1, af2);
    }

    #[test]
    fn test_serde_missing_props() {
        let af1 = assert_ok!(AndroidFirmwareInfo::try_new(
            TEST_DEVICE_STATE.to_bytes_with_nul(),
            &[],
            &[],
            TEST_PK_DIGEST.to_bytes_with_nul(),
        ));
        let af2 = assert_ok!(AndroidFirmwareInfo::ref_from_bytes(af1.as_bytes()));
        assert_eq!(&af1, af2);

        assert_eq!(af2.device_state(), Ok(Some(TEST_DEVICE_STATE)));
        assert_eq!(af2.verified_boot_state(), Ok(None));
        assert_eq!(af2.vbmeta_digest(), Ok(None));
        assert_eq!(af2.vbmeta_public_key_digest(), Ok(Some(TEST_PK_DIGEST)));
    }

    #[test]
    fn test_serde_too_large() {
        let af = AndroidFirmwareInfo::try_new(&[], &[], &[], &[9u8; 520]);
        assert_eq!(af, Err(Error::PayloadTooLarge { size: 520, max: MAX_PAYLOAD_SIZE }));
    }
}
