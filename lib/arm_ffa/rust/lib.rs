/*
 * Copyright (c) 2025 Google Inc. All rights reserved
 *
 * Permission is hereby granted, free of charge, to any person obtaining
 * a copy of this software and associated documentation files
 * (the "Software"), to deal in the Software without restriction,
 * including without limitation the rights to use, copy, modify, merge,
 * publish, distribute, sublicense, and/or sell copies of the Software,
 * and to permit persons to whom the Software is furnished to do so,
 * subject to the following conditions:
 *
 * The above copyright notice and this permission notice shall be
 * included in all copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
 * EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
 * MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
 * IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
 * CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
 * TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
 * SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
 */

#![no_std]

use crate::sys::arm_ffa_get_init_state;
use crate::sys::arm_ffa_get_version;
use crate::sys::arm_ffa_init_state;
use crate::sys::arm_ffa_is_receiving_notifications_supported;
use crate::sys::arm_ffa_is_sending_notifications_supported;
use crate::sys::arm_ffa_mem_reclaim;
use crate::sys::arm_ffa_mem_share_kernel_buffer;
use crate::sys::arm_ffa_msg_send_direct_req2;
use crate::sys::arm_ffa_register_direct_req2_handler;
use crate::sys::arm_ffa_signal_notification;
use crate::sys::arm_ffa_subscribe_notification;
use crate::sys::arm_ffa_unsubscribe_notification;
use crate::sys::smc_ret18;

use core::mem::MaybeUninit;
use log::error;
use peer_id::Uuid;
use rust_support::mmu::ArchMmuFlags;
use rust_support::paddr_t;
use rust_support::status_t;
use rust_support::Error as LkError;
use zerocopy::FromZeros;

pub use crate::sys::arm_ffa_partition_info_get_count;
pub use crate::sys::arm_ffa_partition_info_get_desc;
pub use crate::sys::ffa_part_info_desc as FFAPartInfoDesc;

// bindgen'ed as u32; exposing this as a usize avoids casts in many places
pub const ARM_FFA_MSG_EXTENDED_ARGS_COUNT: usize =
    crate::sys::ARM_FFA_MSG_EXTENDED_ARGS_COUNT as usize;

pub use crate::sys::FFA_PAGE_SIZE;

mod sys {
    #![allow(unused)]
    #![allow(non_camel_case_types)]
    use peer_id::uuid_t;
    include!(env!("BINDGEN_INC_FILE"));
}

pub type EndpointID = u16;

/// An FFA memory handle that has been shared with an endpoint.
///
/// The caller must call `mem_reclaim` on memory handles to avoid leaking memory to other FFA
/// endpoints.
#[derive(Debug)]
pub struct MemoryHandle(u64);

impl MemoryHandle {
    /// Get the value of the FFA memory handle.
    pub fn get(&self) -> u64 {
        // This can be safe because mem_reclaim accepts `Self` instead of `u64` and freeing through
        // C's arm_ffa_mem_reclaim will require unsafe anyway.
        self.0
    }
}

pub struct DirectResp2 {
    pub sender_id: EndpointID,
    pub params: [u64; ARM_FFA_MSG_EXTENDED_ARGS_COUNT],
}

#[derive(Debug)]
pub enum FFAInitState {
    Uninit,
    InitSuccess { major_version: u16, minor_version: u16 },
    InitFailed,
}

pub fn get_init_state() -> FFAInitState {
    // SAFETY: This function only reads a static which is only written to once during an LK init
    // hook. LK init hooks run sequentially so it has no safety requirements to avoid data races
    // when reading from this variable.
    let init_state = unsafe { arm_ffa_get_init_state() };
    match init_state {
        arm_ffa_init_state::ARM_FFA_INIT_FAILED => FFAInitState::InitFailed,
        arm_ffa_init_state::ARM_FFA_INIT_UNINIT => FFAInitState::Uninit,
        arm_ffa_init_state::ARM_FFA_INIT_SUCCESS => {
            // SAFETY: This function reads a static which is only written to once during an LK init
            // hook. LK init hooks run sequentially so it has no safety requirements to avoid data
            // races when reading from this variable. We also ensured that arm_ffa_get_init_state
            // returned success to avoid triggering an assert in this function.
            let version = unsafe { arm_ffa_get_version() };
            let major_version = (version >> 16) as u16;
            let minor_version = (version & 0xFFFF) as u16;
            FFAInitState::InitSuccess { major_version, minor_version }
        }
    }
}

/// Register a callback for a given FFA endpoint service.
///
/// The handler is called every time an FFA_MSG_SEND_DIRECT_REQ2 with the given UUID is received.
/// The handler takes the sender VM ID and the DIRECT_REQ2 params as arguments. The pointee is then
/// returned to the FFA endpoint as the response parameters in FFA_MSG_SEND_DIRECT_RESP2.
///
/// # Safety
///
/// The callback passed to this function is allowed to treat its params pointer argument as a
/// mutable reference to a 14-element u64 array, but must not have any other safety requirements.
pub unsafe fn register_direct_req2_handler(
    endpoint_service: Uuid,
    handler: unsafe extern "C" fn(u16, *mut u64) -> status_t,
) -> Result<(), LkError> {
    // SAFETY: This schedules calling the unsafe handler function at a later point. Registering
    // the handler itself is thread-safe since arm_ffa_register_direct_req2_handler grabs a spinlock
    // before modifying any internal static variables. The safety requirements of calling the
    // callback are delegated to the safety requirements of this function.
    let rc = unsafe { arm_ffa_register_direct_req2_handler(endpoint_service, Some(handler)) };
    LkError::from_lk(rc)?;
    Ok(())
}

/// Send an FFA_MSG_SEND_DIRECT_REQ2 request with a given UUID to an FFA endpoint with a given ID.
pub fn msg_send_direct_req2(
    endpoint_uuid: Uuid,
    endpoint_id: EndpointID,
    msg: &[u64; ARM_FFA_MSG_EXTENDED_ARGS_COUNT],
) -> Result<DirectResp2, LkError> {
    let mut resp = smc_ret18::new_zeroed();
    let msg_ptr = msg.as_ptr();
    // SAFETY: Resp points to a mutable smc_ret18. This function blocks and resp is
    // on the stack so it remains valid for the duration of the function call.
    let rc =
        unsafe { arm_ffa_msg_send_direct_req2(endpoint_uuid, endpoint_id, msg_ptr, &raw mut resp) };
    LkError::from_lk(rc)?;
    // FFA_MSG_SEND_DIRECT_RESP2 puts the endpoint ID for the source (of the response) in the top 16
    // bits of r1. It should match the endpoint_id of the request.
    let sender_id = (resp.r1 >> 16) as u16;
    if endpoint_id != sender_id {
        error!(
            "endpoint IDs mismatch between request ({endpoint_id:?}) and response ({sender_id:?})"
        );
        return Err(LkError::ERR_NOT_VALID);
    }

    // SAFETY: It's valid to access the union in resp as req2_params to create a copy since it was
    // just populated by the call to arm_ffa_msg_send_direct_req2.
    Ok(DirectResp2 { sender_id, params: unsafe { resp.__bindgen_anon_1.req2_params } })
}

/// Share memory with an FFA endpoint specified by receiver id and returns an FFA memory handle.
///
/// # Safety
///
/// The callee must ensure the buffer described by paddr and num_ffa_pages may be shared with other
/// FFA endpoints. Any accesses to that memory after it is shared must be synchronized using some
/// well-defined protocol. The caller must also ensure that flags matches the arch_mmu_flags passed
/// to vmm_alloc_obj when the shared memory was allocated.
pub unsafe fn mem_share_kernel_buffer(
    receiver_id: u16,
    paddr: paddr_t,
    num_ffa_pages: usize,
    arch_mmu_flags: ArchMmuFlags,
) -> Result<MemoryHandle, LkError> {
    let mut handle = 0;
    // SAFETY: Safety delegated to the caller. See function documentation for details.
    let rc = unsafe {
        arm_ffa_mem_share_kernel_buffer(
            receiver_id,
            paddr,
            num_ffa_pages,
            arch_mmu_flags.bits(),
            &raw mut handle,
        )
    };
    LkError::from_lk(rc)?;
    Ok(MemoryHandle(handle))
}

/// Reclaim memory shared with another FFA endpoint using the FFA memory handle.
///
/// The other FFA endpoints must have relinquished the memory for this to succeed. If this fails it
/// returns the memory handle to allow retrying the reclaim.
pub fn mem_reclaim(handle: MemoryHandle) -> Result<(), (MemoryHandle, LkError)> {
    // SAFETY: Safety delegated to the caller. See function documentation for details.
    let rc = unsafe { arm_ffa_mem_reclaim(handle.get()) };
    LkError::from_lk(rc).map_err(|e| (handle, e))?;
    Ok(())
}

/// Returns the number of FFA endpoints exposing the given UUID.
pub fn partition_info_get_count(uuid: Uuid) -> Result<usize, LkError> {
    let mut num_desc = 0;
    // SAFETY: `num_desc` is a valid storage location for the duration of the call.
    let rc = unsafe { arm_ffa_partition_info_get_count(uuid, &raw mut num_desc) };
    if rc < 0 {
        LkError::from_lk(rc)?;
    }
    Ok(num_desc)
}

/// Returns an iterator over info descriptors for all partitions exposing the given UUID.
///
/// `descs` must be a slice of at least the number of partitions supporting the UUID (which can be
/// discovered with `partition_info_get_count`). Otherwise an error is returned. Passing a larger
/// slice than necessary will return an iterator over fewer elements.
pub fn partition_info_get_desc(
    uuid: Uuid,
    descs: &mut [MaybeUninit<FFAPartInfoDesc>],
) -> Result<impl Iterator<Item = &FFAPartInfoDesc>, LkError> {
    let mut count_out = 0;
    let num_desc = descs.len();
    // SAFETY: `desc` points to a slice large enough for the expected number of partitions that may
    // be returned and `count_out` is a valid storage location for the duration of the call. The
    // cast is necessary because the declaration generated by bindgen for
    // arm_ffa_partition_info_get_desc expects a *mut FFAPartInfoDesc even though the implementation
    // does not require the array elements to be initialized.
    let rc = unsafe {
        arm_ffa_partition_info_get_desc(
            uuid,
            num_desc,
            descs.as_mut_ptr().cast::<FFAPartInfoDesc>(),
            &raw mut count_out,
        )
    };
    if rc < 0 {
        LkError::from_lk(rc)?;
    }
    // SAFETY: If arm_ffa_partition_info_get_desc succeeded we can assume elements 0 though
    // `count_out` have valid partition info descriptors.
    Ok(descs[0..count_out].iter().map(|e| unsafe { e.assume_init_ref() }))
}

pub type BitNumber = usize;

/// Returns true if sending FF-A notifications is supported.
pub fn is_sending_notifications_supported() -> bool {
    // SAFETY: This function only reads a static which is only written to once during an LK init
    // hook. LK init hooks run sequentially so it has no safety requirements to avoid data races
    // when reading from this variable.
    unsafe { arm_ffa_is_sending_notifications_supported() }
}

/// Returns true if receiving FF-A notifications is supported.
pub fn is_receiving_notifications_supported() -> bool {
    // SAFETY: This function only reads a static which is only written to once during an LK init
    // hook. LK init hooks run sequentially so it has no safety requirements to avoid data races
    // when reading from this variable.
    unsafe { arm_ffa_is_receiving_notifications_supported() }
}

/// Subscribes to notifications from a given sender.
pub fn subscribe_notification(
    sender_ffa_id: EndpointID,
    handler: extern "C" fn(BitNumber) -> status_t,
) -> Result<BitNumber, LkError> {
    // SAFETY: `handler` is a function pointer, so it's fine if it's called concurrently.
    // We know it will be valid to call as long as it's registered because it'll be valid
    // the whole life of the program.
    let rc = unsafe { arm_ffa_subscribe_notification(sender_ffa_id, Some(handler)) };
    if rc < 0 {
        LkError::from_lk(rc)?;
    }
    rc.try_into().map_err(|_| LkError::ERR_BAD_STATE)
}

/// Unsubscribes from notifications from a given sender.
pub fn unsubscribe_notification(
    sender_ffa_id: EndpointID,
    bit_number: BitNumber,
) -> Result<(), LkError> {
    // SAFETY: The underlying C implementation searches for and deletes the
    // subscription node. If the subscription does not exist, it returns an error.
    // No argument values cause undefined behavior.
    let rc = unsafe { arm_ffa_unsubscribe_notification(sender_ffa_id, bit_number) };
    if rc < 0 {
        LkError::from_lk(rc)?;
    }
    Ok(())
}

/// Signals a notification to a receiver.
pub fn signal_notification(
    receiver_ffa_id: EndpointID,
    bit_number: BitNumber,
) -> Result<(), LkError> {
    // SAFETY: This call simply triggers an FF-A SMC with the provided arguments.
    // No argument values cause undefined behavior.
    let rc = unsafe { arm_ffa_signal_notification(receiver_ffa_id, bit_number) };
    if rc < 0 {
        LkError::from_lk(rc)?;
    }
    Ok(())
}
