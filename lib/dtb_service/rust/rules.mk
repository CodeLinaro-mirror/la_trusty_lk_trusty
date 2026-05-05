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
MODULE_CRATE_NAME := dtb_service

MODULE_SDK_LIB_NAME := dtb_service-rust

MODULE_LIBRARY_DEPS += \
	$(call FIND_CRATE,log) \
	$(call FIND_CRATE,thiserror) \
	packages/modules/Virtualization/libs/libfdt \
	trusty/kernel/lib/vmm_obj_service/rust \

MODULE_BINDGEN_ALLOW_TYPES :=

MODULE_BINDGEN_ALLOW_VARS := \
	NO_ERROR \

MODULE_BINDGEN_ALLOW_FUNCTIONS := \
	dtb_get \

MODULE_BINDGEN_SRC_HEADER := $(LOCAL_DIR)/bindings.h

include make/library.mk
