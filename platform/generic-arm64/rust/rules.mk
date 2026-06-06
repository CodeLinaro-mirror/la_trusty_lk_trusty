LOCAL_DIR := $(GET_LOCAL_DIR)

MODULE := $(LOCAL_DIR)

MODULE_RUST_EDITION := 2021
MODULE_CRATE_NAME := platform_generic_arm64

MODULE_SRCS += \
	$(LOCAL_DIR)/src/lib.rs \

MODULE_LIBRARY_DEPS += \
	$(call FIND_CRATE,log) \
	$(LKROOT)/dev/virtio/vsock-rust \
	packages/modules/Virtualization/libs/libfdt \
	trusty/kernel/lib/dtb_service/rust \
	trusty/user/base/lib/liballoc-rust \

include make/library.mk
