/*
 * Copyright (c) 2024 Google Inc. All rights reserved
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
#![feature(new_uninit)]
#![feature(raw_ref_op)]

use core::ffi::CStr;
use core::marker::PhantomPinned;
use core::pin::Pin;
use rust_support::{
    ktipc::{ktipc_port_acl, ktipc_server, ktipc_server_new, ktipc_server_start},
    mmu::PAGE_SIZE,
    vmm::{
        vmm_get_kernel_aspace, vmm_get_obj, vmm_obj_service, vmm_obj_service_add,
        vmm_obj_service_create_ro, vmm_obj_service_destroy, vmm_obj_slice, vmm_obj_slice_init,
        vmm_obj_slice_release, VmmPageArray,
    },
    Error,
};
use trusty_std::boxed::Box;

fn create_obj_service_ro(
    port: &'static CStr,
    acl: &'static ktipc_port_acl,
    slice: &vmm_obj_slice,
    size: usize,
) -> Result<*mut vmm_obj_service, Error> {
    let mut svc: *mut vmm_obj_service = core::ptr::null_mut();
    // SAFETY: port and acl are static and therefore valid for the lifetime of vmm_obj_service.
    let rc = unsafe { vmm_obj_service_create_ro(port.as_ptr(), acl, slice.obj, 0, size, &mut svc) };
    if rc < 0 {
        log::error!("Failed to create service {:X}", rc);
        Error::from_lk(rc)?;
    }
    Ok(svc)
}

struct VmmObj {
    page_array: VmmPageArray,
    slice: vmm_obj_slice,
    _marker: PhantomPinned,
}
impl VmmObj {
    fn new(page_array: VmmPageArray) -> Result<Pin<Box<Self>>, Error> {
        let aspace = vmm_get_kernel_aspace();
        let ptr = page_array.ptr();
        let size = page_array.size();
        let mut slice = Box::<Self>::new_uninit();
        // SAFETY: Initializes a vmm_obj_slice to a default state. Slice is allocated above.
        unsafe { vmm_obj_slice_init(&raw mut (*slice.as_mut_ptr()).slice) };
        // SAFETY: Move page_array since we're aliasing it's pointer and want to prevent anyone
        // else from accessing it. This also ensures that underlying memory remains allocated for
        // the lifetime of VmmObj.
        unsafe { (*slice.as_mut_ptr()).page_array = page_array };
        // SAFETY: The object has been initialized by the two operations above.
        let mut slice = unsafe { slice.assume_init() };
        // SAFETY: ptr allocated by the vmm service. slice has been default initialized above and
        // is populated by this call with the object backing aligned buffer.
        let rc = unsafe { vmm_get_obj(aspace, ptr as usize, size, &mut slice.as_mut().slice) };
        if rc < 0 {
            Error::from_lk(rc)?;
        }
        // obj_ref in vmm_obj_slice cannot be moved, to convert this into Pin.
        let slice = Box::<VmmObj>::into_pin(slice);
        Ok(slice)
    }
}

impl Drop for VmmObj {
    fn drop(&mut self) {
        // SAFETY: Deallocating resources on failure. vmm_obj_slice_release is safe to call on an
        // object in the default state.
        unsafe { vmm_obj_slice_release(&mut self.slice) };
    }
}

/// Shares a buffer with the TAs specified in acl.
///
/// # Arguments
///
/// * `buffer` - a buffer to share with TAs.
/// * `port` - a tipc port name for TAs to request the mapped buffer.
/// * `acl` - a ktipc_port_acl specifying which trust zones may connect and which apps may connect.
///     If uuids is empty, any app may connect.
///
pub fn share_buffer(
    buffer: &[u8],
    port: &'static CStr,
    acl: &'static ktipc_port_acl,
) -> Result<(), Error> {
    let aligned_size = buffer.len().next_multiple_of(PAGE_SIZE as usize);

    let mut page_array = VmmPageArray::new(port, aligned_size, 0, 0)?;
    page_array.as_mut_slice()[..buffer.len()].copy_from_slice(buffer);

    let slice = VmmObj::new(page_array)?;

    let srv = ktipc_server_new(port);
    // srv becomes owned by a new thread in ktipc_server_start, so leak the box to ensure Rust
    // doesn't deallocate it.
    let srv: *mut ktipc_server = Box::<ktipc_server>::leak(srv);
    // SAFETY: srv has been intentionally leaked and ownership is transferred to a thread create by
    // ktipc_server_start.
    let rc = unsafe { ktipc_server_start(srv) };
    if rc < 0 {
        log::error!("Failed to create thread: {:X}", rc);
        Error::from_lk(rc)?;
    }

    let mut svc = create_obj_service_ro(port, acl, &slice.slice, aligned_size)?;

    // SAFETY: vmm_obj_service_add add a new service (svc) to the ktipc server (srv). srv has
    // already been moved to its own thread and svc now becomes owned by srv.
    let rc = unsafe { vmm_obj_service_add(svc, srv) };
    if rc < 0 {
        log::error!("Failed to add service: {:X}", rc);
        // SAFETY: Deallocating resources on failure.
        unsafe { vmm_obj_service_destroy(&mut svc) };
        Error::from_lk(rc)?;
    }

    Ok(())
}
