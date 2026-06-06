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
#![feature(cfg_version)]
// C string literals were stabilized in Rust 1.77
#![cfg_attr(not(version("1.77")), feature(c_str_literals))]
use acpi::aml::namespace::AmlName;
use acpi::aml::pci_routing::{PciRoutingTable, Pin};
use acpi::aml::AmlError;
use acpi::rsdp::Rsdp;
use acpi::sdt::mcfg;
use acpi::{AcpiTables, Handle, Handler, PciAddress, PhysicalMapping};

use rust_support::{
    init::lk_init_level,
    mmu::{ARCH_MMU_FLAG_CACHED, ARCH_MMU_FLAG_PERM_NO_EXECUTE, ARCH_MMU_FLAG_PERM_RO, PAGE_SIZE},
    vmm::{vmm_alloc_physical, vmm_free_region, vmm_get_kernel_aspace},
    LK_INIT_HOOK,
};

use core::ffi::{c_uint, c_void};
use core::ptr::NonNull;
use core::str::FromStr;

const PAGE_MASK: usize = PAGE_SIZE as usize - 1;

#[derive(Clone)]
struct LkAcpiHandler;

impl Handler for LkAcpiHandler {
    // SAFETY: map_physical_region get passed a valid physical address range
    // if the assumptions below are met. It returns a read-only mapping to
    // that region and the caller must not create any mutable references
    // from the returned pointe.
    unsafe fn map_physical_region<T>(
        &self,
        physical_address: usize,
        size: usize,
    ) -> PhysicalMapping<Self, T> {
        let page_paddr = physical_address & !PAGE_MASK;
        let offset = physical_address - page_paddr;
        let aligned_size = (size + offset + PAGE_MASK) & !PAGE_MASK;
        let mut ptr: *mut c_void = core::ptr::null_mut();
        let ret = vmm_alloc_physical(
            vmm_get_kernel_aspace(),
            c"rust-acpi".as_ptr() as _,
            aligned_size,
            &mut ptr,
            0,
            page_paddr,
            0,
            ARCH_MMU_FLAG_CACHED | ARCH_MMU_FLAG_PERM_RO | ARCH_MMU_FLAG_PERM_NO_EXECUTE,
        );

        // If vmm_alloc_physical failed, panic.
        // Ideally we should return an error to the caller in that case, but
        // the api defined by the acpi crate does not allow that.
        if ret != 0 {
            panic!("vmm_alloc_physical failed, but map_physical_region is not allowed to return an error")
        }

        let nonnullptr = NonNull::new(ptr.wrapping_add(offset) as _).unwrap();

        PhysicalMapping {
            physical_start: physical_address,
            virtual_start: nonnullptr,
            region_length: size,
            mapped_length: aligned_size - offset,
            handler: Self,
        }
    }
    fn unmap_physical_region<T>(region: &PhysicalMapping<Self, T>) {
        let ptr = region.virtual_start.as_ptr() as _;
        // SAFETY:: ptr came from vmm_alloc_physical
        unsafe { vmm_free_region(vmm_get_kernel_aspace(), ptr) };
    }

    fn read_u8(&self, _: usize) -> u8 {
        todo!("read_u8")
    }
    fn read_u16(&self, _: usize) -> u16 {
        todo!("read_u16")
    }
    fn read_u32(&self, _: usize) -> u32 {
        todo!("read_u32")
    }
    fn read_u64(&self, _: usize) -> u64 {
        todo!("read_u64")
    }
    fn write_u8(&self, _: usize, _: u8) {
        todo!("write_u8")
    }
    fn write_u16(&self, _: usize, _: u16) {
        todo!("write_u16")
    }
    fn write_u32(&self, _: usize, _: u32) {
        todo!("write_u32")
    }
    fn write_u64(&self, _: usize, _: u64) {
        todo!("write_u64")
    }
    fn read_io_u8(&self, _: u16) -> u8 {
        todo!("read_io_u8")
    }
    fn read_io_u16(&self, _: u16) -> u16 {
        todo!("read_io_u16")
    }
    fn read_io_u32(&self, _: u16) -> u32 {
        todo!("read_io_u32")
    }
    fn write_io_u8(&self, _: u16, _: u8) {
        todo!("write_io_u8")
    }
    fn write_io_u16(&self, _: u16, _: u16) {
        todo!("write_io_u16")
    }
    fn write_io_u32(&self, _: u16, _: u32) {
        todo!("write_io_u32")
    }
    fn read_pci_u8(&self, _: PciAddress, _: u16) -> u8 {
        todo!("read_pci_u8")
    }
    fn read_pci_u16(&self, _: PciAddress, _: u16) -> u16 {
        todo!("read_pci_u16")
    }
    fn read_pci_u32(&self, _: PciAddress, _: u16) -> u32 {
        todo!("read_pci_u32")
    }
    fn write_pci_u8(&self, _: PciAddress, _: u16, _: u8) {
        todo!("write_pci_u8")
    }
    fn write_pci_u16(&self, _: PciAddress, _: u16, _: u16) {
        todo!("write_pci_u16")
    }
    fn write_pci_u32(&self, _: PciAddress, _: u16, _: u32) {
        todo!("write_pci_u32")
    }
    fn nanos_since_boot(&self) -> u64 {
        todo!("nanos_since_boot")
    }
    fn stall(&self, _: u64) {
        todo!("stall")
    }
    fn sleep(&self, _: u64) {
        todo!("sleep")
    }
    fn create_mutex(&self) -> Handle {
        // TODO: Replace this workaround to allow single threaded operation with
        //       an implementation that supports acquire and release on mutexes.
        Handle(0)
    }
    fn acquire(&self, _: Handle, _: u16) -> Result<(), AmlError> {
        todo!("acquire")
    }
    fn release(&self, _: Handle) {
        todo!("release")
    }
}

/// Search the ACPI tables for the physical address which is the base of the MMIO
/// region and pass it to `pci_init_mmio` to initialize the virtio-vsock bridge.
///
/// # Safety
///
/// A caller must ensure that this function is called exactly once during kernel
/// initialization on a system which has a BIOS (as opposed to UEFI systems).
unsafe extern "C" fn platform_acpi_init_func(_level: c_uint) {
    // SAFETY: search_for_rsdp_bios searches for a RSDP on BIOS systems.
    // It is not safe to call on a UEFI system. crosvm currently emulates
    // a BIOS system.
    let rsdp = match unsafe { Rsdp::search_for_on_bios(LkAcpiHandler) } {
        Ok(rdsp) => rdsp,
        Err(error) => {
            log::error!("Rsdp::search_for_on_bios failed: {error:?}");
            return;
        }
    };

    let acpi_tables = match AcpiTables::from_rsdp(LkAcpiHandler, rsdp.physical_start) {
        Ok(acpi_tables) => acpi_tables,
        Err(error) => {
            log::error!("failed to construct ACPI tables: {error:?}");
            return;
        }
    };
    let mcfg_table = match acpi_tables.find_table::<mcfg::Mcfg>() {
        Some(mcfg_table) => mcfg_table,
        None => {
            log::error!("failed to find mcfg table");
            return;
        }
    };
    let mcfg_entries = mcfg_table.entries();
    let entry = mcfg_entries[0];

    let entry_size = (1 + entry.bus_number_end as usize - entry.bus_number_start as usize) << 20;

    let callback = |_bus, device: u8, function: u8| {
        // Don't capture `acpi_tables` from outer scope as it would make closure `FnOnce`.
        let acpi_tables = AcpiTables::from_rsdp(LkAcpiHandler, rsdp.physical_start)
            .expect("found ACPI tables from rsdp");
        let platform = acpi::platform::AcpiPlatform::new(acpi_tables, LkAcpiHandler)
            .expect("initialized high-level view of ACPI tables");
        let interpreter = acpi::aml::Interpreter::new_from_platform(&platform)
            .expect("initialized AML interpreter");
        // crosvm hard-codes the PCI routing table at this path (see x86_64/src/lib.rs).
        let prt_path =
            AmlName::from_str("\\_SB_.PC00._PRT").unwrap().resolve(&AmlName::root()).unwrap();
        let pci_routing = PciRoutingTable::from_prt_path(prt_path, &interpreter)
            .expect("initialized PCI routing table");

        log::debug!("PCI routing info: {:?}", pci_routing);

        let descriptor = [Pin::IntA, Pin::IntB, Pin::IntC, Pin::IntD]
            .iter()
            .find_map(|&pin| {
                pci_routing.route(device as u16, function as u16, pin, &interpreter).ok()
            })
            .expect("Could not find a route for any PCI pin");

        Some(descriptor.irq + 0x30 /* TODO: bindgen x86_interrupts.h:PIC1_BASE_INTR */)
    };

    // SAFETY:
    // - Information read out of the ACPI tables is trusted and pressumed valid.
    // - `pci_paddr` obtained from the `mcfg` ACPI table.
    // - `pci_size` derived from information in the `mcfg` ACPI table.
    // - `cfg_size` is constant and a valid size for a PCI ECAM
    // - `get_int_vector`, returns the IRQ vector to use for a PCI vsock device.
    // - `pci_init_mmio_with_interrupt_callback` was not called previously.
    unsafe {
        vsock::pci_init_mmio_with_interrupt_callback(
            entry.base_address as usize,
            entry_size,
            1usize << 15,
            callback,
        )
        .expect("PCI initialization succeeded")
    };
}

LK_INIT_HOOK!(platform_acpi_init, platform_acpi_init_func, lk_init_level::LK_INIT_LEVEL_THREADING);
