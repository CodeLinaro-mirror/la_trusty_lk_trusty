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

use crate::sys::TRUSTY_AT_SELF_PEER_IDS;
use crate::{trusty_peer_id, trusty_peer_id_vmid_ffa, TrustyPeerIdRef};
use core::ffi::c_ulong;
use core::iter::Iterator;
use core::mem::{size_of, size_of_val};

extern "C" {
    // Import getauxval manually instead of using the libc crate
    // because that creates a circular dependency:
    // peer_id -> libc -> trusty-sys -> peer_id
    fn getauxval(r#type: c_ulong) -> c_ulong;
}

pub struct PeerIdIterator {
    auxval: *const u8,
}

impl PeerIdIterator {
    pub fn from_auxval() -> Self {
        // SAFETY: This is a pure libc call that takes and returns an integer
        let auxval = unsafe { getauxval(TRUSTY_AT_SELF_PEER_IDS as c_ulong) };
        Self { auxval: auxval as *const u8 }
    }

    pub fn ffa_vmids() -> impl Iterator<Item = u16> {
        Self::from_auxval().filter_map(|peer_id| {
            // If the current peer ID is a VMID_FFA, return the numerical value
            peer_id.try_as_concrete::<trusty_peer_id_vmid_ffa>().ok().map(|vmid_ffa| vmid_ffa.id)
        })
    }
}

impl Iterator for PeerIdIterator {
    // The auxvals live permanently on the stack of the program
    type Item = TrustyPeerIdRef<'static>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.auxval.is_null() {
            // The kernel did not return any IDs
            return None;
        }

        let size_ptr = self.auxval.cast::<u64>();
        assert!(size_ptr.is_aligned(), "auxval is not aligned correctly for u64");
        // SAFETY: The pointer is non-zero per the check above,
        // and the kernel should have aligned this correctly.
        let size = unsafe { *size_ptr };
        if size == 0 {
            // Reached the terminator, no more IDs
            return None;
        }
        let new_auxval = self.auxval.wrapping_add(size_of_val(&size));
        assert!(new_auxval > self.auxval, "overflow while parsing self peer IDs");
        self.auxval = new_auxval;

        let size = usize::try_from(size).expect("peer ID size too large");
        assert!(size >= size_of::<trusty_peer_id>(), "invalid size {size} of peer ID");

        let peer_id_ptr = self.auxval.cast::<trusty_peer_id>();
        assert!(peer_id_ptr.is_aligned(), "auxval is not aligned correctly for peer ID");
        // SAFETY: The pointer is non-zero, aligned, and the
        // kernel is telling us there are at least size bytes of
        // data at that address.
        let peer_id_ref = unsafe { TrustyPeerIdRef::from_raw_parts(&*peer_id_ptr, size) };

        let new_auxval = self.auxval.wrapping_add(size);
        assert!(new_auxval > self.auxval, "overflow while parsing self peer IDs");
        self.auxval = new_auxval;

        Some(peer_id_ref)
    }
}
