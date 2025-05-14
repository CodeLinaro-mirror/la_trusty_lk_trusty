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

//! This library registers a little kernel init hook to
//! map a DICE handover from a device tree if it is present.

#![no_std]

use core::ffi::c_uint;
use dtb_service::{get_dtb, map_reserved_memory};
use rust_support::{init::lk_init_level, LK_INIT_HOOK};
use rust_support::{
    ipc::IPC_PORT_ALLOW_TA_CONNECT,
    ktipc::{ktipc_port_acl, uuid},
};

// 9b3c1e9e-1808-4b98-8fa9-8592dff3a337
const AUTHMGR_FE_UUID: uuid = uuid {
    time_low: 0x9b3c1e9e,
    time_mid: 0x1808,
    time_hi_and_version: 0x4b98,
    clock_seq_and_node: [0x8f, 0xa9, 0x85, 0x92, 0xdf, 0xf3, 0xa3, 0x37],
};
const UUIDS: [*const uuid; 1] = [&AUTHMGR_FE_UUID as *const uuid];
const KTIPC_PORT_ACL_AUTHMGR_FE_ONLY: &ktipc_port_acl = &ktipc_port_acl {
    flags: IPC_PORT_ALLOW_TA_CONNECT,
    uuid_num: UUIDS.len() as u32,
    uuids: (&UUIDS).as_ptr(),
    extra_data: core::ptr::null(),
};

/// An init hook to share the DICE handover to user space.
///
/// This hook does not panic and returns early on any errors encountered
/// during the process of retrieving the dtb, finding the reserved-memory
/// region for the DICE handover, or mapping that memory region. User
/// space code that depends on this memory can choose how to fail. This
/// gives flexibility for running the same kernel in environments where
/// certain reserved-memory nodes may not be populated. For example, an
/// unprotected VM or a protected VM launched without pvmfw.
extern "C" fn share_dice_handover_hook(_level: c_uint) {
    let fdt = match get_dtb() {
        Ok(x) => x,
        Err(e) => return log::error!("Could not retrieve global dtb: {e}"),
    };

    let reserved_mem = match fdt.node(c"/reserved-memory") {
        Ok(Some(x)) => x,
        Ok(None) => return log::error!("Reserved memory node not found"),
        Err(e) => return log::error!("Error getting reserved memory node: {e}"),
    };

    let _ = map_reserved_memory(&reserved_mem, c"google,open-dice", KTIPC_PORT_ACL_AUTHMGR_FE_ONLY)
        .inspect_err(|e| {
            log::error!("Failed to map reserved memory node google,open-dice {}", e);
        });
}

LK_INIT_HOOK!(
    share_dice_handover,
    share_dice_handover_hook,
    // Apps are started at LK_INIT_LEVEL_APPS + 1
    lk_init_level::LK_INIT_LEVEL_APPS
);
