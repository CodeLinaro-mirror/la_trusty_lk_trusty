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

use android_firmware::AndroidFirmwareInfo;
use core::ffi::c_uint;
use dtb_service::{get_dtb, map_reserved_memory};
use peer_id::Uuid;
use rust_support::{init::lk_init_level, LK_INIT_HOOK};
use rust_support::{ipc::IPC_PORT_ALLOW_TA_CONNECT, ktipc::ktipc_port_acl};
use zerocopy::IntoBytes;

// 9b3c1e9e-1808-4b98-8fa9-8592dff3a337
const AUTHMGR_FE_UUID: Uuid = Uuid {
    time_low: 0x9b3c1e9e,
    time_mid: 0x1808,
    time_hi_and_version: 0x4b98,
    clock_seq_and_node: [0x8f, 0xa9, 0x85, 0x92, 0xdf, 0xf3, 0xa3, 0x37],
};
const DICE_SHARED_MEM_UUIDS: [*const Uuid; 1] = [&AUTHMGR_FE_UUID as *const Uuid];

// 5f902ace-5e5c-4cd8-ae54-87b88c22ddaf
const KEYMINT_UUID: Uuid = Uuid {
    time_low: 0x5f902ace,
    time_mid: 0x5e5c,
    time_hi_and_version: 0x4cd8,
    clock_seq_and_node: [0xae, 0x54, 0x87, 0xb8, 0x8c, 0x22, 0xdd, 0xaf],
};

const FIRMWARE_ANDROID_UUIDS: [*const Uuid; 1] = [&KEYMINT_UUID as *const Uuid];

const KTIPC_PORT_ACL_AUTHMGR_FE_ONLY: &ktipc_port_acl = &ktipc_port_acl {
    flags: IPC_PORT_ALLOW_TA_CONNECT,
    uuid_num: DICE_SHARED_MEM_UUIDS.len() as u32,
    uuids: (&DICE_SHARED_MEM_UUIDS).as_ptr(),
    extra_data: core::ptr::null(),
};

const KTIPC_PORT_ACL_KEYMINT_ONLY: &ktipc_port_acl = &ktipc_port_acl {
    flags: IPC_PORT_ALLOW_TA_CONNECT,
    uuid_num: FIRMWARE_ANDROID_UUIDS.len() as u32,
    uuids: (&FIRMWARE_ANDROID_UUIDS).as_ptr(),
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

fn share_android_firmware_info(af: AndroidFirmwareInfo) {
    let _ = vmm_obj_service_rust::share_slice(
        af.as_bytes(),
        0,
        c"android,firmware",
        KTIPC_PORT_ACL_KEYMINT_ONLY,
    )
    .inspect_err(|e| {
        log::error!("Failed to share AndroidFirmwareInfo {e}");
    });
}

extern "C" fn share_android_bootloader_info_hook(_level: c_uint) {
    let fdt = match get_dtb() {
        Ok(x) => x,
        Err(e) => {
            log::warn!(
                "Could not retrieve global dtb. Defaulting to empty AndroidFirmwareInfo: {e}"
            );
            return share_android_firmware_info(AndroidFirmwareInfo::new_empty());
        }
    };

    let firmware_android = match fdt.node(c"/firmware/android") {
        Ok(Some(x)) => x,
        Ok(None) => {
            log::warn!("/firmware/android not found. Defaulting to empty AndroidFirmwareInfo.");
            return share_android_firmware_info(AndroidFirmwareInfo::new_empty());
        }
        Err(e) => {
            log::warn!("Error getting /firmware/android node. Defaulting to empty AndroidFirmwareInfo: {e}");
            return share_android_firmware_info(AndroidFirmwareInfo::new_empty());
        }
    };

    let af = match AndroidFirmwareInfo::try_from_fdt_node(&firmware_android) {
        Ok(af) => af,
        Err(e) => {
            log::warn!("Error building AndroidFirmwareInfo. Defaulting to empty AndroidFirmwareInfo: {e:?}");
            AndroidFirmwareInfo::new_empty()
        }
    };

    share_android_firmware_info(af);
}

LK_INIT_HOOK!(
    share_dice_handover,
    share_dice_handover_hook,
    // Apps are started at LK_INIT_LEVEL_APPS + 1
    lk_init_level::LK_INIT_LEVEL_APPS
);

LK_INIT_HOOK!(
    share_android_bootloader_info,
    share_android_bootloader_info_hook,
    // Apps are started at LK_INIT_LEVEL_APPS + 1
    lk_init_level::LK_INIT_LEVEL_APPS
);
