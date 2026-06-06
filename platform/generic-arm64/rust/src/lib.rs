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

// This code is called from an init hook (`LK_INIT_LEVEL_THREADING`) that
// runs late enough for us to allocate
use alloc::vec::Vec;

use core::ffi::c_uint;
use dtb_service::get_dtb;
use libfdt::Fdt;
use libfdt::FdtError;
use libfdt::Phandle;
use rust_support::init::lk_init_level;
use rust_support::LK_INIT_HOOK;

use vsock::pci_init_mmio_with_interrupt_callback;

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

    let callback = |bus, device, function| {
        get_interrupt_vector(dtb, bus, device, function, /* INTA */ 1)
            .inspect_err(|e| {
                log::error!("Failed to parse interrupt vector out of device tree: {e:?}")
            })
            .ok()
    };

    // SAFETY:
    // - `pci_paddr`: device tree promises this is a valid physical address pointing to the
    //    base of the MMIO region. The region has a `'static` lifetime.
    // - `pci_size`: device tree promises that this sizes the region referenced by `pci_paddr`.
    // - `cfg_size`: is valid for a Type 1 (MMIO) configuration space per the PCI Express
    //   Base Specification.
    // - `callback: returns the interrupt vector for a given PCI device when the device
    //   tree is valid and contains the necessary information.
    // - `pci_init_mmio_with_interrupt_callback` has not been called previously
    unsafe { pci_init_mmio_with_interrupt_callback(pci_addr, pci_size, 1 << 11, callback) }
        .expect("successfully initialized PCI vsock driver")
}

fn get_interrupt_vector(
    fdt: &Fdt,
    bus: u8,
    device: u8,
    function: u8,
    pin: u8,
) -> Result<u32, FdtError> {
    let (bus, device, function) =
        ((bus as u32) << 16, (device as u32) << 11, (function as u32) << 8);
    let bus_device_function = bus | device | function;

    let pci = fdt.root().next_compatible(c"pci-host-cam-generic")?.ok_or(FdtError::NotFound)?;

    // DTSpec v0.4 2.3.5:  [...] assume a default value of 2 for #address-cells
    let addr_cells = pci.getprop_u32(c"#address-cells")?.unwrap_or(2) as usize;
    if addr_cells == 0 {
        log::error!("Expected #address-cells to be > 0");
        return Err(FdtError::BadNCells);
    };

    let interrupt_cells =
        pci.getprop_u32(c"#interrupt-cells")?.ok_or(FdtError::BadNCells)? as usize;
    if interrupt_cells != 1 {
        log::error!("Expected #interrupt-cells ({interrupt_cells}) to be 1");
        return Err(FdtError::BadNCells);
    };

    let interrupt_parent = {
        let mut map = pci.getprop_cells(c"interrupt-map")?.ok_or(FdtError::NotFound)?;

        // interrupt parent phandle is in the cell after the child addr cells and interrupt cells
        let parent_cell = map.nth(addr_cells + interrupt_cells).ok_or(FdtError::BadLayout)?;

        let parent_phandle = match Phandle::new(parent_cell) {
            Some(phandle) => phandle,
            None => {
                log::error!("Failed to construct phandle to interrupt parent");
                return Err(FdtError::BadValue);
            }
        };
        fdt.node_with_phandle(parent_phandle)?.ok_or(FdtError::BadPhandle)?
    };

    let compat = interrupt_parent.getprop_str(c"compatible")?.ok_or(FdtError::NotFound)?;
    // The `compatible` property is a list of null-terminated strings
    let compat_str = compat.to_str().map_err(|e| {
        log::error!("String conversion failed for compatible property: {e}");
        FdtError::BadValue
    })?;
    if !compat_str.split('\0').any(|s| s == "arm,gic-v3") {
        log::error!("Interrupt controller is not compatible with arm,gic-v3. Found: {:?}", compat);
        return Err(FdtError::BadValue);
    }

    let parent_addr_cells =
        interrupt_parent.getprop_u32(c"#address-cells")?.ok_or(FdtError::NotFound)? as usize;

    let parent_interrupt_cells =
        interrupt_parent.getprop_u32(c"#interrupt-cells")?.ok_or(FdtError::NotFound)? as usize;

    if parent_interrupt_cells != 3 {
        log::error!("Expected arm,gic-v3 data to occupy three cells");
        return Err(FdtError::BadNCells);
    }

    let mask: Vec<u32> =
        pci.getprop_cells(c"interrupt-map-mask")?.ok_or(FdtError::NotFound)?.collect();

    // Mask applies to child PCI addr cells and interrupt cells so it should
    // match their combined length
    if mask.len() != addr_cells + interrupt_cells {
        log::error!(
            "Invalid interrupt-map-mask length: {}, expected: {}",
            mask.len(),
            addr_cells + interrupt_cells,
        );
        return Err(FdtError::BadLayout);
    }

    let row_len =
        addr_cells /* child PCI address */ +
        interrupt_cells /* interrupt pin */ +
        1 /* interrupt phandle */  +
        parent_addr_cells /* unused */ +
        parent_interrupt_cells /* IRQ data [type, number, trigger] */;
    let map: Vec<u32> =
        pci.getprop_cells(c"interrupt-map")?.ok_or(FdtError::NotFound).unwrap().collect();

    if map.len() % row_len != 0 {
        log::error!(
            "Expected row length ({}) to evenly divide interrupt-map length ({})",
            row_len,
            map.len()
        );
        return Err(FdtError::BadLayout);
    }

    let target_bdf = bus_device_function & mask[0];
    let target_pin = (pin as u32) & mask[addr_cells];

    for row in map.chunks(row_len) {
        // Apply mask to child PCI addr and pin (addr_cells + interrupt_cells)
        let masked_child_pci_addr_and_pin =
            row.iter().zip(mask.as_slice()).map(|(addr, mask)| addr & mask).collect::<Vec<u32>>();

        // First masked cell contains bus-device-function; the last contains pin
        let masked_bdf = masked_child_pci_addr_and_pin[0];
        let masked_pin = masked_child_pci_addr_and_pin[addr_cells];

        if masked_child_pci_addr_and_pin[1..addr_cells].iter().any(|&x| x != 0) {
            log::error!("Expected unused PCI address cells to be masked out");
            return Err(FdtError::BadValue);
        }

        // Linux ignores parent address cells; we warn if non-zero
        if row[addr_cells + interrupt_cells + 1..].iter().take(parent_addr_cells).any(|&x| x != 0) {
            log::warn!("Parent address cells were non-zero!");
        }

        if masked_bdf == target_bdf && masked_pin == target_pin {
            // We can use fixed indices since we've validated that
            // `parent_interrupt_cells` is 3.
            let irq_type = row[row_len - 3];
            let irq_num = row[row_len - 2];

            // Assumes interrupt controller is arm,gic-v3 which we have
            // previously checked
            return match irq_type {
                0 => Ok(irq_num + 32), // SPI
                1 => Ok(irq_num + 16), // PPI
                _ => {
                    log::error!("Unknown GIC irq type: {irq_type}");
                    Err(FdtError::BadValue)
                }
            };
        }
    }

    log::error!("No interrupt vector found for bus: {bus}, device: {device}, function: {function}");
    Err(FdtError::NotFound)
}

// TODO: Move this and the x86 PCI init hooks to vsock-rust
LK_INIT_HOOK!(platform_fdt_init, platform_fdt_init_func, lk_init_level::LK_INIT_LEVEL_THREADING);
