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

//! # Interface library for communicating with the system state service.

#![no_std]

use core::slice::from_raw_parts;
use libfdt::{Fdt, FdtError, FdtNode};
use thiserror::Error;

#[allow(non_upper_case_globals)]
#[allow(non_camel_case_types)]
#[allow(unused)]
pub mod sys {
    include!(env!("BINDGEN_INC_FILE"));
}

#[derive(Error, Debug)]
pub enum DtbServiceError {
    #[error("failed to construct Fdt {0}")]
    FailedFdtConstruction(FdtError),
    #[error("failed to retrieve global device tree {0}")]
    NoGlobalDeviceTree(rust_support::Error),
}

/// Get a static reference to the device tree, if it has been set and
/// is successfully validated.
pub fn get_dtb() -> Result<&'static Fdt, DtbServiceError> {
    let mut fdt_ptr: *const u8 = core::ptr::null_mut();
    let mut fdt_size = 0usize;
    // SAFETY: Neither pointer is retained by dtb_get. dbt_get does not read from *fdt_ptr.
    let rc = unsafe { sys::dtb_get(&mut fdt_ptr as *mut *const u8, &mut fdt_size) };
    if rc != sys::NO_ERROR as i32 || fdt_ptr.is_null() {
        return Err(DtbServiceError::NoGlobalDeviceTree(
            // We know rc != NO_ERROR so unwrap_err on from_lk should be a safe assumption
            rust_support::Error::from_lk(rc).unwrap_err(),
        ));
    }
    // SAFETY: Outputs from dtb_get are defined to be static, read only, and span the size returned.
    // fdt_ptr has already been checked for null.
    let fdt = unsafe { from_raw_parts(fdt_ptr, fdt_size) };

    libfdt::Fdt::from_slice(fdt).map_err(|e| DtbServiceError::FailedFdtConstruction(e))
}
