LOCAL_DIR := $(GET_LOCAL_DIR)

MODULE := $(LOCAL_DIR)

MODULE_CRATE_NAME := platform_generic_x86_64

MODULE_SRCS += \
	$(LOCAL_DIR)/src/lib.rs \

MODULE_LIBRARY_DEPS += \
	external/lk/lib/rust_support \
	external/rust/crates/acpi \
	external/rust/crates/log \

include make/library.mk
