# Copyright (c) 2025, Google Inc. All rights reserved
#
# Permission is hereby granted, free of charge, to any person obtaining
# a copy of this software and associated documentation files
# (the "Software"), to deal in the Software without restriction,
# including without limitation the rights to use, copy, modify, merge,
# publish, distribute, sublicense, and/or sell copies of the Software,
# and to permit persons to whom the Software is furnished to do so,
# subject to the following conditions:
#
# The above copyright notice and this permission notice shall be
# included in all copies or substantial portions of the Software.
#
# THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
# EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
# MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
# IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
# CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
# TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
# SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

LOCAL_DIR := $(GET_LOCAL_DIR)

MODULE := $(LOCAL_DIR)

MODULE_RUST_EDITION := 2021
MODULE_CRATE_NAME := psci_boot

MODULE_SRCS := $(LOCAL_DIR)/src/lib.rs

MODULE_DEPS := \
	$(call FIND_CRATE,log) \
	$(call FIND_CRATE,smccc) \
	packages/modules/Virtualization/libs/libfdt \
	trusty/kernel/lib/dtb_service/rust \

# rustc requires the el3 target feature to compile the smc instruction
MODULE_RUSTFLAGS += \
	-C target-feature=+el3 \

MODULE_BINDGEN_ALLOW_TYPES += \
	arm_gic_affinities \

MODULE_BINDGEN_ALLOW_VARS := \
	_start \
	DEFAULT_SHADOW_STACK_SIZE \
	DEFAULT_STACK_SIZE \

MODULE_BINDGEN_SRC_HEADER := $(LOCAL_DIR)/bindings.h

MODULE_RUST_USE_CLIPPY := true

GLOBAL_DEFINES += \
	DYNAMIC_IDLE_THREAD_STACKS=1 \

include make/library.mk
