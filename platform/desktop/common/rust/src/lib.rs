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

use android_firmware::AndroidFirmwareInfo;
use dtb_service::map_reserved_memory;
use libfdt::Fdt;
use peer_id::Uuid;
use rust_support::{ipc::IPC_PORT_ALLOW_TA_CONNECT, ktipc::ktipc_port_acl};
use zerocopy::IntoBytes;

/// UUID of the gsc_svc app.
const GSC_SVC_UUID: Uuid = Uuid {
    time_low: 0x77026d06,
    time_mid: 0xbe0f,
    time_hi_and_version: 0x4604,
    clock_seq_and_node: [0xa6, 0xd5, 0xf7, 0x29, 0x38, 0x8a, 0x44, 0x5b],
};
const UUIDS: [*const Uuid; 1] = [&GSC_SVC_UUID as *const Uuid];
const KTIPC_PORT_ACL_GSC_ONLY: &ktipc_port_acl = &ktipc_port_acl {
    flags: IPC_PORT_ALLOW_TA_CONNECT,
    uuid_num: UUIDS.len() as u32,
    uuids: (&UUIDS).as_ptr(),
    extra_data: core::ptr::null(),
};

/// UUID of the keymint_app:
/// 5f902ace-5e5c-4cd8-ae54-87b88c22ddaf
const KEYMINT_UUID: Uuid = Uuid {
    time_low: 0x5f902ace,
    time_mid: 0x5e5c,
    time_hi_and_version: 0x4cd8,
    clock_seq_and_node: [0xae, 0x54, 0x87, 0xb8, 0x8c, 0x22, 0xdd, 0xaf],
};
/// UUID of keymint_strongbox_app:
/// c6b5b730-f21c-480b-ad6f-cc197680b76c
const STRONGBOX_UUID: Uuid = Uuid {
    time_low: 0xc6b5b730,
    time_mid: 0xf21c,
    time_hi_and_version: 0x480b,
    clock_seq_and_node: [0xad, 0x6f, 0xcc, 0x19, 0x76, 0x80, 0xb7, 0x6c],
};
const FIRMWARE_ANDROID_UUIDS: [*const Uuid; 2] =
    [&KEYMINT_UUID as *const Uuid, &STRONGBOX_UUID as *const Uuid];
const KTIPC_PORT_ACL_KEYMINT_WITH_STRONGBOX: &ktipc_port_acl = &ktipc_port_acl {
    flags: IPC_PORT_ALLOW_TA_CONNECT,
    uuid_num: FIRMWARE_ANDROID_UUIDS.len() as u32,
    uuids: (&FIRMWARE_ANDROID_UUIDS).as_ptr(),
    extra_data: core::ptr::null(),
};

const KTIPC_PORT_ACL_ANY: &ktipc_port_acl = &ktipc_port_acl {
    flags: IPC_PORT_ALLOW_TA_CONNECT,
    uuid_num: 0,
    uuids: core::ptr::null(),
    extra_data: core::ptr::null(),
};

static DEFAULT_SEED: [u8; 36] = [
    0x5d, 0x2a, 0xc7, 0xf3, 0xcb, 0x6e, 0x0c, 0xcb, 0xd6, 0xda, 0x88, 0x6e, 0x64, 0xfb, 0x24, 0xae,
    0x40, 0xcf, 0x4a, 0x50, 0x9c, 0x82, 0x9e, 0x57, 0x90, 0xac, 0xcc, 0x7b, 0x10, 0x43, 0x0f, 0x7a,
    0x01, 0x00, 0x00, 0x00,
];

pub fn map_default_seed() {
    log::error!("Mapping default versioned seed.");
    vmm_obj_service_rust::share_slice(
        &DEFAULT_SEED,
        0,
        &c"google,versioned-seed",
        KTIPC_PORT_ACL_ANY,
    )
    .unwrap();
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
        if let Err(e) = map_reserved_memory(&reserved_mem, name, acl) {
            log::error!("Failed to map {name:?} {e:?}.");
        }
    }

    // TODO(b/425687205): Remove default seed one versioned CDIs are implemented.
    if map_reserved_memory(&reserved_mem, &c"google,versioned-seed", KTIPC_PORT_ACL_ANY).is_err() {
        map_default_seed();
    }
}

fn share_android_firmware_info(af: AndroidFirmwareInfo) {
    let _ = vmm_obj_service_rust::share_slice(
        af.as_bytes(),
        0,
        c"android,firmware",
        KTIPC_PORT_ACL_KEYMINT_WITH_STRONGBOX,
    )
    .inspect_err(|e| {
        log::error!("Failed to share AndroidFirmwareInfo {e}");
    });
}

pub fn share_android_firmware_info_if_available(fdt: &Fdt) {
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
