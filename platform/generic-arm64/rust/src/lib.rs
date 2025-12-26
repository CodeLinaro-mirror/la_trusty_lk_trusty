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

use core::ffi::c_uint;
use dtb_service::get_dtb;
use rust_support::init::lk_init_level;
use rust_support::LK_INIT_HOOK;
use vsock::pci_init_mmio;

// TODO: Replace panics in this function with logging and returning to allow a VM to continue
// booting without the PCI vsock driver.
unsafe extern "C" fn platform_fdt_init_func(_level: c_uint) {
    let dtb = get_dtb().expect("failed to get dtb");

    let mut pci_node_iter = dtb
        .compatible_nodes(c"pci-host-cam-generic")
        .expect("no nodes compatible with pci-host-cam-generic");
    let node = pci_node_iter.next().expect("no nodes found");

    let mut pci_reg_iter = node
        .reg()
        .expect("failed to get reg prop")
        .expect("no reg prop in pci-host-cam-generic node");
    let reg = pci_reg_iter.next().expect("no regs found");

    let pci_addr: usize = reg.addr.try_into().unwrap();
    let pci_size: usize = reg.size.expect("reg prop did not contain size").try_into().unwrap();

    // TODO: Remove the extern "C" pci_init_mmio and call the rust version directly
    // SAFETY: the first argument must be a valid physical address pointing to the base of the MMIO
    // region. The second argument must be the size of the MMIO region and be valid under the PCI
    // express version implemented by the system. `pci_init_mmio` must not have been called
    // previously.
    let res = unsafe { pci_init_mmio(pci_addr, pci_size, 1 << 11) };
    if res != 0 {
        panic!("failed to init PCI vsock driver")
    };
}

// TODO: Move this and the x86 PCI init hooks to vsock-rust
LK_INIT_HOOK!(platform_fdt_init, platform_fdt_init_func, lk_init_level::LK_INIT_LEVEL_THREADING);
