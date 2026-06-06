# Copyright (C) 2025 The Android Open Source Project
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#      http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
#

LOCAL_DIR := $(GET_LOCAL_DIR)

MODULE := $(LOCAL_DIR)

MODULE_SRCS := $(LOCAL_DIR)/src/lib.rs

MODULE_RUST_EDITION := 2021
MODULE_CRATE_NAME := android_firmware

MODULE_LIBRARY_DEPS += \
	$(call FIND_CRATE,log) \
	$(call FIND_CRATE,zerocopy) \

# TODO: This is fine since we don't really need this functionality in user space,
# but it's weird that this dep is usable both in the kernel and in user space but
# not when it is a shared lib between the two.
ifeq ($(call TOBOOL,$(TRUSTY_USERSPACE)),false)
	MODULE_LIBRARY_DEPS += \
		packages/modules/Virtualization/libs/libfdt \

	MODULE_RUSTFLAGS += --cfg 'feature="from_fdt"'
endif

MODULE_RUST_USE_CLIPPY := true
MODULE_RUST_TESTS := true

MANIFEST := $(LOCAL_DIR)/manifest.json

include make/library.mk
