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

//! This library provides and registers a little kernel pre threading init function to map desktop
//! specific reserved memory nodes from the device tree into the gsc_svc trusted app.

#![no_std]

use core::ffi::CStr;
use libfdt::{Fdt, FdtError, FdtNode};
use rust_support::{
    ipc::IPC_PORT_ALLOW_TA_CONNECT,
    ktipc::{ktipc_port_acl, uuid},
};

/// UUID of the gsc_svc app.
const GSC_SVC_UUID: uuid = uuid {
    time_low: 0x77026d06,
    time_mid: 0xbe0f,
    time_hi_and_version: 0x4604,
    clock_seq_and_node: [0xa6, 0xd5, 0xf7, 0x29, 0x38, 0x8a, 0x44, 0x5b],
};
const UUIDS: [*const uuid; 1] = [&GSC_SVC_UUID as *const uuid];
const KTIPC_PORT_ACL_GSC_ONLY: &ktipc_port_acl = &ktipc_port_acl {
    flags: IPC_PORT_ALLOW_TA_CONNECT,
    uuid_num: UUIDS.len() as u32,
    uuids: (&UUIDS).as_ptr(),
    extra_data: core::ptr::null(),
};
const KTIPC_PORT_ACL_ANY: &ktipc_port_acl = &ktipc_port_acl {
    flags: IPC_PORT_ALLOW_TA_CONNECT,
    uuid_num: 0,
    uuids: core::ptr::null(),
    extra_data: core::ptr::null(),
};

fn map_reserved_memory(
    reserved_mem: &FdtNode,
    name: &'static CStr,
    acl: &'static ktipc_port_acl,
) -> Result<(), FdtError> {
    let node = reserved_mem.next_compatible(name)?.ok_or(FdtError::NotFound)?;
    let mut reg_itr =
        node.reg().expect("Could not get reg address").expect("Could not get reg address");
    let reg = reg_itr.next().expect("Could not get reg address");
    vmm_obj_service_rust::share_sized_buffer(
        reg.addr as *const u8,
        reg.size.unwrap_or(0) as usize,
        0,
        name,
        acl,
    )
    .expect("Could not share boot params");
    if reg_itr.next().is_some() {
        log::warn!("Found unexpected address is reg node. Ignoring.");
    }
    Ok(())
}

// TODO(b/413491839): Panic if these aren't available one protected mode is fully supported.
pub fn share_reserved_memory_if_available(fdt: &Fdt) {
    let reserved_mem = match fdt.node(c"/reserved-memory") {
        Ok(Some(x)) => x,
        Ok(None) => return log::error!("Reserved memory node not found"),
        Err(e) => return log::error!("Error getting reserved memory node: {e}"),
    };

    let boot_params = [
        (c"google,open-dice", KTIPC_PORT_ACL_ANY),
        (c"google,session-key-seed", KTIPC_PORT_ACL_GSC_ONLY),
        (c"google,early-entropy", KTIPC_PORT_ACL_GSC_ONLY),
        (c"google,auth-token-key-seed", KTIPC_PORT_ACL_GSC_ONLY),
    ];

    for (name, acl) in boot_params {
        if map_reserved_memory(&reserved_mem, name, acl).is_err() {
            log::error!("Failed to map {:?}.", name);
        }
    }
}
