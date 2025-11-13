LOCAL_DIR := $(GET_LOCAL_DIR)

MODULE := $(LOCAL_DIR)

MODULE_CRATE_NAME := platform_generic_arm64

MODULE_SRCS += \
	$(LOCAL_DIR)/src/lib.rs \

MODULE_LIBRARY_DEPS += \
	$(call FIND_CRATE,log) \
	$(LKROOT)/dev/virtio/vsock-rust \
	trusty/kernel/lib/dtb_service/rust \

include make/library.mk
