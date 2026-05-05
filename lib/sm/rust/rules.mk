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
MODULE_CRATE_NAME := sm

MODULE_SRCS += \
	$(LOCAL_DIR)/lib.rs \

MODULE_ADD_IMPLICIT_DEPS := false

MODULE_DEPS := \
	$(LKROOT)/lib/rust_support \
	trusty/kernel/lib/extmem/rust \
	trusty/kernel/lib/sm \
	trusty/user/base/lib/liballoc-rust \
	trusty/user/base/lib/libcompiler_builtins-rust \
	trusty/user/base/lib/libcore-rust \

MODULE_BINDGEN_ALLOW_FUNCTIONS := \
	sm_intc_raise_doorbell_irq \
	sm_vm_del_ref \
	sm_vm_get \
	sm_vm_notifier_init \
	sm_vm_notifier_register \
	sm_vm_notifier_unregister \

MODULE_BINDGEN_ALLOW_TYPES := \
	sm_vm \
	sm_vm_notifier \

MODULE_BINDGEN_SRC_HEADER := $(LOCAL_DIR)/bindings.h

MODULE_RUST_USE_CLIPPY := true

MODULE_BINDGEN_WRAP_STATIC_FNS := true

MODULE_BINDGEN_FLAGS := \
	--with-derive-custom sm_vm_notifier=Default \

# When bindgen runs on this module it will attempt to create bindings for these types. rust_support
# and extmem provide them so we blocklist them in this call to bindgen and use those instead so they
# can be used interchangeably with any other modules that use them.
MODULE_BINDGEN_BLOCK_TYPES := \
	status_t \
	list_node \
	obj_ref \
	ext_mem_obj_id_t \

include make/library.mk
