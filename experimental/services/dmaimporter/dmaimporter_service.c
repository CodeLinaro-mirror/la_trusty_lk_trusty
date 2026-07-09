/*
 * Copyright (c) 2026, Google Inc. All rights reserved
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

#include <assert.h>
#include <stdint.h>
#define LOCAL_TRACE 0

#include <err.h>
#include <inttypes.h>
#include <lib/ktipc/ktipc.h>
#include <lib/trusty/ipc.h>
#include <lib/trusty/ipc_msg.h>
#include <lib/trusty/uuid.h>
#include <lk/init.h>
#include <lk/list.h>
#include <lk/trace.h>

#include <interface/dmaimporter/dmaimporter.h>

#include <kernel/vm.h>
#include <lib/device_tree/libfdt_helpers.h>
#include <lib/dtb_service/dtb_service.h>
#include <lib/extmem/extmem.h>
#include <lib/smc/smc.h>
#include <lib/trusty/memref.h>
#include <libfdt.h>
#include <uapi/mm.h>

/* Next hypercall code returns page but forces hypervisor/kernel to clear it */
#define ARM_SMCCC_MEM_RELIQUINSH 0xc6000009 /* 0xc600_0009 */

#define ARM_SMCCC_MEM_RELIQUINSH_NO_POISON_FLAG 1

/* Next hypercall code returns page without clearing it */
#define ARM_SMCCC_MEM_RELIQUINSH_NO_POISON 0xc600000c /* 0xc600_000c */

#define ARM_SMCCC_KVM_FUNC_HYP_MEMINFO 0xc6000002 /* 0xc600_0002 */
#define INVALID_PARAMETER ((uint64_t)-3)

#define ARM_SMCCC_MEM_SHARE 0xc6000003   /* 0xc600_0003 */
#define ARM_SMCCC_MEM_UNSHARE 0xc6000004 /* 0xc600_0004 */

#define SMC_CUSTOM_VENDOR_MODULE 0x123

#define DMAIMPORTER_SRV_NAME DMAIMPORTER_PORT

/*
 * Definitions here give 128MB, defining as start and end to make clear that
 * it doesn't overlap the secure buffer area
 */
#define HOST_SHARED_BUFFER_RANGE_START 0x84000000
#define HOST_SHARED_BUFFER_RANGE_END 0x8C000000
#define HOST_SHARED_BUFFER_RANGE_SIZE \
    (HOST_SHARED_BUFFER_RANGE_END - HOST_SHARED_BUFFER_RANGE_START)

#define SECURE_BUFFER_RANGE_START 0x90000000
#define SECURE_BUFFER_RANGE_END 0xA8000000
#define SECURE_BUFFER_RANGE_SIZE \
    (SECURE_BUFFER_RANGE_END - SECURE_BUFFER_RANGE_START)

/*
 * TODO: Put correct value for MEM_OBJ_ID; currently using a value that can be
 * recognized
 */
#define MEM_OBJ_ID 8276

#define AUTH_TOKEN_SIZE 64

struct dmaimporter_chan_ctx {
    struct handle* chan;
    uint32_t req_cmd;
    uint64_t req_size;
    uint64_t req_ipa;
    struct handle* res_handle[1];
    int error;
    bool send_blocked;
    int64_t cmd_response;
};

/*
 * While we can calculate range_num_granules given the range_size, we store
 * the 3 to avoid constant recalculation
 */
struct mem_range {
    uint64_t start_ipa;
    uint64_t size;
    uint64_t num_granules;
};

static mutex_t module_globals_lock = MUTEX_INITIAL_VALUE(module_globals_lock);

/*
 * Helper function that given an IPA will get back the global object
 * used to manage the type of buffer (host shared or secure).
 * Calls to this function shall be done while holding lock
 * `module_globals_lock`. Lock shall be release only once we are done
 * working with the returned list and its elements.
 */
static struct shared_memory_object_grp* get_buffers(uint64_t ipa);

/* object representing a single mappable memory object */
struct shared_memory_objects {
    struct list_node node;
    bool in_use;
    bool mem_obj_destroyed;
    struct mem_range range;
};

/*
 * Granule is the protection size used by the hypervisor (like a page).
 * Value is retrieved through `get_kvm_granule_size`, we are not protecting
 * this global with a lock because it is initialized on
 * `dmaimporter_ktipc_server_init`, before there would be any concurrent calls
 */
static uint64_t m_granule_size;

static uint64_t get_kvm_granule_size(void) {
    if (m_granule_size == 0) {
        struct smc_ret8 hvc_res =
                hvc8(ARM_SMCCC_KVM_FUNC_HYP_MEMINFO, 0, 0, 0, 0, 0, 0, 0);
        if (hvc_res.r0 == INVALID_PARAMETER) {
            TRACEF("%s: ARM_SMCCC_KVM_FUNC_HYP_MEMINFO failed\n", __func__);
        } else {
            m_granule_size = hvc_res.r0;
        }
    }
    return m_granule_size;
}

static int initialize_range(struct mem_range* range,
                            uint64_t start_ipa,
                            uint64_t size) {
    uint64_t granule_size = get_kvm_granule_size();
    if (granule_size == 0) {
        TRACEF("%s: couldn't get granule size\n", __func__);
        return ERR_BAD_STATE;
    }
    range->num_granules = (size / granule_size);
    range->start_ipa = start_ipa;
    range->size = size;
    return NO_ERROR;
}

/* Type to be used on functions to communicate with the hypervisor */
typedef int (*acquire_release_pkvm_fp)(struct mem_range*);

/*
 * Structure representing all the different memory areas of single type (host
 * shared or secure) that has been mapped, along with the hypervisor calls
 * needed to be used at allocation and release time
 */
struct shared_memory_object_grp {
    struct list_node* list;
    acquire_release_pkvm_fp acquire_pkvm;
    acquire_release_pkvm_fp release_pkvm;
    uint64_t buffer_type;
};

/*
 * ARM_SMCCC_MEM_SHARE and ARM_SMCCC_MEM_UNSHARE can return no error without
 * sharing the whole range. This function iterates over the range until all
 * of it has been shared/unshared
 */
static int mem_share_unshare_worker(struct mem_range* range, bool share) {
    const char* op = share ? "ARM_SMCCC_MEM_SHARE" : "ARM_SMCCC_MEM_UNSHARE";
    uint64_t hvc_code = share ? ARM_SMCCC_MEM_SHARE : ARM_SMCCC_MEM_UNSHARE;
    uint64_t current_start = range->start_ipa;
    uint64_t remaining_granules = range->num_granules;
    uint64_t granule_size = get_kvm_granule_size();
    if (granule_size == 0) {
        TRACEF("%s: Couldn't get granule size\n", __func__);
        return ERR_BAD_STATE;
    }
    do {
        LTRACEF("%s: %s called with base 0x%lx and granule size %lu\n",
                __func__, op, current_start, remaining_granules);
        struct smc_ret8 hvc_res = hvc8(hvc_code, current_start,
                                       remaining_granules, 0, 0, 0, 0, 0);
        if (hvc_res.r0 == INVALID_PARAMETER) {
            TRACEF("%s: %s failed invalid parameter (%lu)\n", __func__, op,
                   hvc_res.r0);
            return ERR_BAD_STATE;
        }
        if ((hvc_res.r0 != 0) || (hvc_res.r1 > remaining_granules)) {
            TRACEF("%s: %s invalid return value (%lu), granules: %lu\n",
                   __func__, op, hvc_res.r0, hvc_res.r1);
            return ERR_BAD_STATE;
        }
        LTRACEF("%s: Number of shared granules: %lu\n", __func__, hvc_res.r1);
        remaining_granules -= hvc_res.r1;
        current_start += (hvc_res.r1 * granule_size);
    } while (remaining_granules);
    return NO_ERROR;
}

/*
 * For host shared buffers, this function will allow the host side (Android)
 * to also use this buffer. Without this call, once the buffer is shared with
 * the VM TA, Android would fault when trying to access it.
 */
static int host_buffer_acquire_pkvm(struct mem_range* range) {
    return mem_share_unshare_worker(range, true);
}

/*
 *For host shared buffers, this function will undo the sharing of the memory
 * range with Android and will release the buffer ownership.
 * ARM_SMCCC_MEM_RELIQUINSH_NO_POISON can be replaced by
 * ARM_SMCCC_MEM_RELIQUINSH.
 */
static int host_buffer_release_pkvm(struct mem_range* range) {
    int unshare_result = mem_share_unshare_worker(range, false);
    if (unshare_result != NO_ERROR) {
        TRACEF("%s: ARM_SMCCC_MEM_UNSHARE failed (%d)\n", __func__,
               unshare_result);
        return ERR_BAD_STATE;
    } else {
        LTRACEF("%s: ARM_SMCCC_MEM_UNSHARE succeeded\n", __func__);
    }
    uint64_t rel_r0 = 0;
    struct smc_ret8 hvc_res_rel;
    uint64_t range_start_ipa = range->start_ipa;
    uint64_t granule_size = get_kvm_granule_size();
    if (granule_size == 0) {
        TRACEF("%s: couldn't get granule size\n", __func__);
        return ERR_BAD_STATE;
    }
#ifdef DMA_RELINQUISH_NO_POISON_AVAILABLE
    uint64_t op = ARM_SMCCC_MEM_RELIQUINSH_NO_POISON;
    uint64_t r3_flags = 0;
#else
    uint64_t op = ARM_SMCCC_MEM_RELIQUINSH;
    uint64_t r3_flags = ARM_SMCCC_MEM_RELIQUINSH_NO_POISON_FLAG;
#endif
    for (uint64_t granule = 0; granule < range->num_granules; granule++) {
        hvc_res_rel = hvc8(op, range_start_ipa, 0, r3_flags, 0, 0, 0, 0);
        if (hvc_res_rel.r0 != 0) {
            rel_r0 = hvc_res_rel.r0;
            TRACEF("%s: ARM_SMCCC_MEM_RELIQUINSH failed (%lu) on address 0x%lx\n",
                   __func__, hvc_res_rel.r0, range_start_ipa);
        }
        range_start_ipa += granule_size;
    }
    if (rel_r0 != 0) {
        return ERR_BAD_STATE;
    }
    return NO_ERROR;
}

static int no_op_function_pkvm(struct mem_range* range) {
    return NO_ERROR;
}

static int convert_fdt_err(int err) {
    if (err == -FDT_ERR_NOTFOUND) {
        return ERR_NOT_FOUND;
    }
    return ERR_NOT_VALID;
}

static int get_auth_token_paddr(paddr_t* at_paddr, size_t* sizep) {
    int rc;
    const uint8_t* dtb;
    size_t dtb_size;
    int offset;

    rc = dtb_get(&dtb, &dtb_size);
    if (rc < 0) {
        LTRACEF("error getting DTB (%d)\n", rc);
        return rc;
    }

    offset = fdt_node_offset_by_compatible(dtb, -1,
                                           "trusty,dma-importer-auth-token");

    if (offset < 0) {
        LTRACEF("error finding trusty,dma-importer-auth-token node (%d)\n",
                offset);
        return convert_fdt_err(offset);
    }

    rc = fdt_node_offset_by_compatible(dtb, offset,
                                       "trusty,dma-importer-auth-token");
    if (rc > offset) {
        dprintf(INFO,
                "Multiple nodes found for trusty,dma-importer-auth-token. Only using the first.\n");
    }

    rc = fdt_helper_get_reg(dtb, offset, 0, at_paddr, sizep);
    if (rc < 0) {
        LTRACEF("error getting reg from trusty,dma-importer-auth-token (%d)\n",
                rc);
        return rc;
    }

    return NO_ERROR;
}

/*
 * Function that needs to be called once when the driver is initialized.
 * It initialize the area to be used for secure buffers.
 */
static int secure_buffer_initialize_pkvm(struct mem_range* range) {
    paddr_t at_paddr = 0;
    vaddr_t at_kvaddr = 0;
    size_t sizep = 0;
    int rc;
    uint64_t fallback_auth_token[8] = {0};
    uint64_t* auth_token = NULL;

    static_assert(sizeof(fallback_auth_token) == AUTH_TOKEN_SIZE);

    LTRACEF("Getting auth token from device tree\n");
    rc = get_auth_token_paddr(&at_paddr, &sizep);

    if (rc == NO_ERROR && sizep < AUTH_TOKEN_SIZE) {
        TRACEF("Reserved memory for auth token too small. %zu extracted but %d required\n",
               sizep, AUTH_TOKEN_SIZE);
        rc = ERR_NOT_VALID;
    }

    /* It is safe to fallback to 0 because older versions of the vendor module
     * do not support auth tokens at all and ignore the upper registers of the
     * SMC. Newer versions of the vendor module treat 0 as an invalid value. */
    if (rc != NO_ERROR) {
        auth_token = fallback_auth_token;
    } else {
        /* We don't set ARCH_MMU_FLAG_PERM_RO because we're going to clear the
         * secret after using it. */
        rc = vmm_alloc_physical(
                vmm_get_kernel_aspace(), "dmaimporter_auth_token",
                page_align(sizep), (void**)&at_kvaddr, 0, at_paddr, 0,
                ARCH_MMU_FLAG_PERM_NO_EXECUTE | ARCH_MMU_FLAG_CACHED);

        if (rc != NO_ERROR) {
            TRACEF("Failed to map auth token into kernel virtual address space (%d)\n",
                   rc);
            return rc;
        }

        /* It's expected that the auth token is at the start of the reserved
         * memory region.*/
        auth_token = (uint64_t*)at_kvaddr;
    }

    static_assert(AUTH_TOKEN_SIZE == 64);

    TRACEF("Initializing %lu granules of secure buffer at address 0x%lx\n",
           range->num_granules, range->start_ipa);

    struct smc_ret18 res =
            smc18(SMC_CUSTOM_VENDOR_MODULE, range->start_ipa,
                  range->num_granules, auth_token[0], auth_token[1],
                  auth_token[2], auth_token[3], auth_token[4], auth_token[5],
                  auth_token[6], auth_token[7], 0, 0, 0, 0, 0, 0, 0);

    if (res.r0 != 0) {
        TRACEF("SMC_CUSTOM_VENDOR_MDOULE failed (%lu)\n", res.r0);
        rc = ERR_BAD_STATE;
    } else {
        rc = NO_ERROR;
    }

    if (at_kvaddr) {
        /*
         * We set up the ability to receive secure buffers once on boot.
         * It's expected that the secret is re-populated per pVM boot so it's
         * safe to wipe it now.
         */
        memset(auth_token, 0, sizep);
        smp_mb();
        arch_clean_invalidate_cache_range(at_kvaddr, sizep);
        vmm_free_region(vmm_get_kernel_aspace(), at_kvaddr);
    }

    return rc;
}

/* For secure buffers, this function will release the buffer ownership. */
static int secure_buffer_release_pkvm(struct mem_range* range) {
    uint64_t rel_r0 = 0;
    struct smc_ret8 hvc_res_rel;
    uint64_t range_start_ipa = range->start_ipa;
    uint64_t granule_size = get_kvm_granule_size();
    if (granule_size == 0) {
        TRACEF("%s: couldn't get granule size\n", __func__);
        return ERR_BAD_STATE;
    }
    for (uint64_t granule = 0; granule < range->num_granules; granule++) {
        hvc_res_rel = hvc8(ARM_SMCCC_MEM_RELIQUINSH, range_start_ipa, 0, 0, 0,
                           0, 0, 0);
        if (hvc_res_rel.r0 != 0) {
            rel_r0 = hvc_res_rel.r0;
            TRACEF("%s: ARM_SMCCC_MEM_RELIQUINSH failed (%lu) on address 0x%lx\n",
                   __func__, rel_r0, range_start_ipa);
        }
        range_start_ipa += granule_size;
    }
    if (rel_r0 != 0) {
        return ERR_BAD_STATE;
    }
    return NO_ERROR;
}

/*
 * Access to following global variables are protected by lock
 * `module_globals_lock`. None of these variables are accessed directly but
 * through the function `get_buffers`.
 */
static struct list_node host_buff_sh_mem_list =
        LIST_INITIAL_VALUE(host_buff_sh_mem_list);

static struct list_node sec_buff_sh_mem_list =
        LIST_INITIAL_VALUE(sec_buff_sh_mem_list);

/* global used to manage all the shared host buffers */
static struct shared_memory_object_grp host_buffers = {
        .list = &host_buff_sh_mem_list,
        .acquire_pkvm = host_buffer_acquire_pkvm,
        .release_pkvm = host_buffer_release_pkvm,
        .buffer_type = HOST_ACCESSIBLE_BUFFER};

/* global used to manage all the secure buffers */
static struct shared_memory_object_grp secure_buffers = {
        .list = &sec_buff_sh_mem_list,
        .acquire_pkvm = no_op_function_pkvm,
        .release_pkvm = secure_buffer_release_pkvm,
        .buffer_type = SECURE_VIDEO_DECODER_INPUT};

static void mem_importer_obj_compat_destroy(struct vmm_obj* vmm_obj) {
    mutex_acquire(&module_globals_lock);
    struct ext_mem_obj* obj = containerof(vmm_obj, struct ext_mem_obj, vmm_obj);
    uint64_t ipa = obj->page_runs[0].paddr;
    struct shared_memory_object_grp* buffers = get_buffers(ipa);
    if (buffers != NULL) {
        struct shared_memory_objects *sh_mem_obj, *temp;
        list_for_every_entry_safe(buffers->list, sh_mem_obj, temp,
                                  struct shared_memory_objects, node) {
            if (sh_mem_obj == NULL) {
                continue;
            }
            if (sh_mem_obj->range.start_ipa == ipa) {
                sh_mem_obj->mem_obj_destroyed = true;
                break;
            }
        }
    } else {
        TRACEF("%s: when destroying vmm_obj couldn't find shared mem object\n",
               __func__);
    }
    free(obj);
    mutex_release(&module_globals_lock);
}

static struct vmm_obj_ops mem_importer_obj_compat_ops = {
        .check_flags = ext_mem_obj_check_flags,
        .get_page = ext_mem_obj_get_page,
        .destroy = mem_importer_obj_compat_destroy,
};

static inline bool address_in_range(uint64_t range_start,
                                    uint64_t range_len,
                                    uint64_t address) {
    uint64_t range_end = range_start + range_len;
    assert(range_end >= range_start);

    return (address >= range_start && address < range_end);
}

static inline bool block_range_overlap(uint64_t range1_start,
                                       uint64_t range1_len,
                                       uint64_t range2_start,
                                       uint64_t range2_len) {
    return address_in_range(range1_start, range1_len, range2_start) ||
           address_in_range(range2_start, range2_len, range1_start);
}

/*
 * Helper function that given an IPA will get back the global object
 * used to manage the type of buffer (host shared or secure).
 * Calls to this function shall be done while holding lock
 * `module_globals_lock`. Lock shall be release only once we are done
 * working with the returned list and its elements.
 */
static struct shared_memory_object_grp* get_buffers(uint64_t ipa) {
    if (address_in_range(HOST_SHARED_BUFFER_RANGE_START,
                         HOST_SHARED_BUFFER_RANGE_SIZE, ipa)) {
        LTRACEF("%s: Received host buffer at address 0x%lx\n", __func__, ipa);
        return &host_buffers;
    } else if (address_in_range(SECURE_BUFFER_RANGE_START,
                                SECURE_BUFFER_RANGE_SIZE, ipa)) {
        LTRACEF("%s: Received secure buffer at address 0x%lx\n", __func__, ipa);
        return &secure_buffers;
    } else {
        TRACEF("%s: invalid ipa provided: 0x%lx\n", __func__, ipa);
        return NULL;
    }
}

static int get_shared_mem_obj(uint64_t ipa,
                              uint64_t size,
                              struct shared_memory_objects** shared_mem_obj,
                              struct handle** handle) {
    if (handle == NULL) {
        return ERR_INVALID_ARGS;
    }

    /* check requested size */
    uint64_t granule_size = get_kvm_granule_size();
    if (granule_size == 0) {
        TRACEF("%s: couldn't get granule size\n", __func__);
        return ERR_BAD_STATE;
    }
    if (size % granule_size) {
        TRACEF("%s: requested size %ldu is not a multiple of the granule %ldu\n",
               __func__, size, granule_size);
        return ERR_INVALID_ARGS;
    }

    int rc = NO_ERROR;

    mutex_acquire(&module_globals_lock);
    struct shared_memory_object_grp* buffers = get_buffers(ipa);
    if (buffers == NULL) {
        mutex_release(&module_globals_lock);
        return ERR_INVALID_ARGS;
    }
    struct shared_memory_objects* sh_mem_obj;
    struct shared_memory_objects* temp;
    /* Check if range overlaps with existing range */
    list_for_every_entry_safe(buffers->list, sh_mem_obj, temp,
                              struct shared_memory_objects, node) {
        if (sh_mem_obj == NULL) {
            continue;
        }
        if (block_range_overlap(sh_mem_obj->range.start_ipa,
                                sh_mem_obj->range.size, ipa, size)) {
            /*
             * Even if if all values match we will not try to return the
             * existing range. We will need to release all handles to release
             * the range, so to keep everything simple we are only creating
             * one reference.
             */
            TRACEF("%s: range ipa: %lx size: %lx  overlaps with requested ipa: %lx size: %lx\n",
                   __func__, sh_mem_obj->range.start_ipa,
                   sh_mem_obj->range.size, ipa, size);
            mutex_release(&module_globals_lock);
            return ERR_INVALID_ARGS;
        }
    }

    /* Allocate a new shared mapped memory object reference */
    struct shared_memory_objects* new_sh_mem_obj =
            calloc(1, sizeof(*new_sh_mem_obj));
    if (new_sh_mem_obj == NULL) {
        /* We run out of memory to hold new mapped memory buffers */
        TRACEF("%s: run out of memory buffer areas\n", __func__);
        mutex_release(&module_globals_lock);
        return ERR_NO_MEMORY;
    }

    struct ext_mem_obj* obj;
    struct obj_ref temp_ref;
    obj = malloc(sizeof(*obj) + ext_mem_obj_page_runs_size(1));
    if (!obj) {
        TRACEF("%s: failed to allocate ext_mem_obj\n", __func__);
        free(new_sh_mem_obj);
        mutex_release(&module_globals_lock);
        return ERR_NO_MEMORY;
    }

    uint arch_mmu_flags = 0;
    arch_mmu_flags |= ARCH_MMU_FLAG_NS | ARCH_MMU_FLAG_PERM_NO_EXECUTE;
    ext_mem_obj_initialize(obj, &(temp_ref), MEM_OBJ_ID, 0,
                           &mem_importer_obj_compat_ops, arch_mmu_flags, 1);
    obj->page_runs[0].paddr = ipa;
    obj->page_runs[0].size = size;

    rc = memref_create_from_vmm_obj(&obj->vmm_obj, 0, size,
                                    MMAP_FLAG_PROT_READ | MMAP_FLAG_PROT_WRITE,
                                    handle);

    if (rc != NO_ERROR) {
        TRACEF("%s: failed (%d) to create memref \n", __func__, rc);
        goto cleanup_shared_mem_object;
    }

    /*
     * Sharing back area so Android side can also access buffer
     * We have alreasy checked that size is multiple of granule_size.
     */
    rc = initialize_range(&(new_sh_mem_obj->range), ipa, size);
    if (rc != NO_ERROR) {
        TRACEF("%s: failed (%d) to initialize range \n", __func__, rc);
        goto cleanup_handle;
    }

    LTRACEF("%s: sharing %ld granules at address %lx\n", __func__,
            new_sh_mem_obj->range.num_granules, ipa);

    int acquire_res = buffers->acquire_pkvm(&(new_sh_mem_obj->range));

    if (acquire_res != NO_ERROR) {
        TRACEF("%s: ARM_SMCCC_MEM_SHARE failed\n", __func__);
        rc = HYPERVISOR_OPERATION_ERROR;
        goto cleanup_handle;
    }
    new_sh_mem_obj->range.size = size;
    new_sh_mem_obj->in_use = true;
    new_sh_mem_obj->mem_obj_destroyed = false;
    *shared_mem_obj = new_sh_mem_obj;

    list_add_tail(buffers->list, &new_sh_mem_obj->node);
    goto cleanup_mutex_release;

cleanup_handle:
    handle_close(*handle);
    *handle = NULL;
cleanup_shared_mem_object:
    free(new_sh_mem_obj);
cleanup_mutex_release:
    mutex_release(&module_globals_lock);
    /*
     * We are releasing our temporary reference, the created memref will keep
     * the object alive (and if we couldn't create a reference we do not want
     * to keep the original object around).
     */
    vmm_obj_del_ref(&obj->vmm_obj, &temp_ref);
    return rc;
}

static int dmaimporter_reply_caller(struct dmaimporter_chan_ctx* ctx) {
    int rc;
    uint32_t num_handles = 0;
    struct dmaimporter_res response = {0};
    /*
     * For now mirroring the rc received when trying to relinquish
     * resources on the response code
     */
    response.cmd_response = ctx->cmd_response;
    if (ctx->error > DMA_IMPORTER_UNRECOVERABLE_ERROR) {
        /* We only keep around unrecoverable errors */
        ctx->error = 0;
    }
    switch (ctx->req_cmd) {
    case MAP_IPA:
        /* send reply */
        if (ctx->res_handle[0] != NULL) {
            num_handles = 1;
        }
        rc = ktipc_send_handles(ctx->chan, ctx->res_handle, num_handles,
                                &response, sizeof(response));
        if (rc < 0) {
            if (rc == ERR_NOT_ENOUGH_BUFFER) {
                /* mark it as send_blocked */
                ctx->send_blocked = true;
            } else {
                TRACEF("%s: failed (%d) to send_reply\n", __func__, rc);
                ctx->error = rc;
            }
        }
        /*
         * Closing the handle so the only one open is the one sent to client,
         * but only if we are not going to retry sending the message later.
         * On the retry case the handle will be closed after either successfully
         * sending it or after failing in such a way that we are not going to
         * send anything back to the caller.
         */
        if ((ctx->res_handle[0] != NULL) && (!ctx->send_blocked)) {
            handle_close(ctx->res_handle[0]);
            ctx->res_handle[0] = NULL;
        }
        break;
    case RELEASE_IPA: {
    }
        rc = ktipc_send(ctx->chan, &response, sizeof(response));
        if (rc < 0) {
            if (rc == ERR_NOT_ENOUGH_BUFFER) {
                /* mark it as send_blocked */
                ctx->send_blocked = true;
            } else {
                TRACEF("%s: failed (%d) to send release ipareply\n", __func__,
                       rc);
                ctx->error = rc;
            }
        }
        break;
    case MEMORY_RANGE_TYPE:
        rc = ktipc_send(ctx->chan, &response, sizeof(response));
        if (rc < 0) {
            if (rc == ERR_NOT_ENOUGH_BUFFER) {
                /* mark it as send_blocked */
                ctx->send_blocked = true;
            } else {
                TRACEF("%s: failed (%d) to send memory range type reply\n",
                       __func__, rc);
                ctx->error = rc;
            }
        }
        break;
    default:
        TRACEF("%s: invalid command (%d) received\n", __func__, ctx->req_cmd);
        ctx->error = ERR_NOT_VALID;
        break;
    }
    return ctx->error;
}

static int dmaimporter_handle_msg(const struct ktipc_port* port,
                                  struct handle* chan,
                                  void* ctx_v) {
    struct dmaimporter_chan_ctx* ctx = ctx_v;
    struct dmaimporter_req req;

    /* check for an error from a previous send attempt */
    if ((ctx->error <= DMA_IMPORTER_UNRECOVERABLE_ERROR) || ctx->send_blocked) {
        return ctx->error; /* can't service it right now */
    }

    /* read request */
    ctx->error =
            ktipc_recv_handles(chan, sizeof(req), NULL, 0, &req, sizeof(req));
    if (ctx->error < 0) {
        TRACEF("%s: failed (%d) to receive msg for chan\n", __func__,
               ctx->error);
        return ctx->error;
    }
    ctx->error = NO_ERROR;

    ctx->req_cmd = req.cmd;
    ctx->req_size = req.len;
    ctx->req_ipa = req.ipa;
    ctx->cmd_response = 0;

    struct shared_memory_objects* sh_mem_obj = NULL;
    struct shared_memory_objects* temp = NULL;

    switch (ctx->req_cmd) {
    case MAP_IPA:
        ctx->res_handle[0] = NULL;
        ctx->error = get_shared_mem_obj(ctx->req_ipa, ctx->req_size,
                                        &sh_mem_obj, &(ctx->res_handle[0]));
        ctx->cmd_response = ctx->error;
        break;
    case RELEASE_IPA:
        LTRACEF("%s: RELEASE_IPA with ipa 0x%lx called\n", __func__,
                ctx->req_ipa);
        mutex_acquire(&module_globals_lock);
        struct shared_memory_object_grp* buffers = get_buffers(ctx->req_ipa);
        if (buffers == NULL) {
            ctx->error = ERR_INVALID_ARGS;
            ctx->cmd_response = ERR_INVALID_ARGS;
            mutex_release(&module_globals_lock);
            return ctx->error;
        }
        ctx->error = ERR_NOT_FOUND;
        ctx->cmd_response = ERR_NOT_FOUND;
        /* Check if range overlaps with existing range */
        list_for_every_entry_safe(buffers->list, sh_mem_obj, temp,
                                  struct shared_memory_objects, node) {
            if (sh_mem_obj == NULL) {
                continue;
            }
            if (sh_mem_obj->range.start_ipa == ctx->req_ipa) {
                LTRACEF("%s: mem area found, call unshare and relinquish hypercall on address: 0x%lx, number granules %ldu\n",
                        __func__, sh_mem_obj->range.start_ipa,
                        sh_mem_obj->range.num_granules);
                if (!sh_mem_obj->mem_obj_destroyed) {
                    /*
                     * The external memory object has not been released, we
                     * cannot ask pKVM to release this memory at this point.
                     */
                    TRACEF("%s: Memory at address %lx still in use\n", __func__,
                           sh_mem_obj->range.start_ipa);
                    ctx->error = ERR_BAD_STATE;
                    ctx->cmd_response = ERR_BAD_STATE;
                    mutex_release(&module_globals_lock);
                    return ctx->error;
                }
                int rel_res = buffers->release_pkvm(&(sh_mem_obj->range));
                if (rel_res == NO_ERROR) {
                    /* relinquish call succeeded */
                    sh_mem_obj->in_use = false;
                    sh_mem_obj->mem_obj_destroyed = false;
                    list_delete(&sh_mem_obj->node);
                    free(sh_mem_obj);
                    ctx->error = NO_ERROR;
                    ctx->cmd_response = NO_ERROR;
                    LTRACEF("%s: release_pkvm succeeded\n", __func__);
                } else {
                    TRACEF("%s: release_pkvm on address %lx failed\n", __func__,
                           sh_mem_obj->range.start_ipa);
                    ctx->error = HYPERVISOR_OPERATION_ERROR;
                    ctx->cmd_response = HYPERVISOR_OPERATION_ERROR;
                    mutex_release(&module_globals_lock);
                    return ctx->error;
                }
                break;
            }
        }
        mutex_release(&module_globals_lock);
        if (ctx->error == ERR_NOT_FOUND) {
            TRACEF("%s: couldn't find requested handle %lx to free\n", __func__,
                   ctx->req_ipa);
        }
        ctx->res_handle[0] = NULL;
        break;
    case MEMORY_RANGE_TYPE:
        ctx->cmd_response = UNKNOWN_BUFFER;
        mutex_acquire(&module_globals_lock);
        struct shared_memory_object_grp* ipa_range_buffers =
                get_buffers(ctx->req_ipa);
        if (ipa_range_buffers == NULL) {
            // Even though setting ctx->error to ERR_INVALID_ARGS will close the
            // channel before delivering ctx->cmd_response, we set both to the
            // same value to keep things consistent.
            ctx->error = ERR_INVALID_ARGS;
            ctx->cmd_response = ERR_INVALID_ARGS;
            mutex_release(&module_globals_lock);
            return ctx->error;
        }
        /* Check if range overlaps with existing range */
        list_for_every_entry(ipa_range_buffers->list, sh_mem_obj,
                             struct shared_memory_objects, node) {
            if (sh_mem_obj == NULL) {
                continue;
            }
            if ((sh_mem_obj->range.start_ipa == ctx->req_ipa) &&
                (sh_mem_obj->range.size == ctx->req_size)) {
                ctx->cmd_response = ipa_range_buffers->buffer_type;
                break;
            }
        }
        mutex_release(&module_globals_lock);
        break;
    default:
        TRACEF("%s: invalid command (%d) received\n", __func__, ctx->req_cmd);
        ctx->error = ERR_NOT_VALID;
        ctx->cmd_response = ERR_NOT_VALID;
        break;
    }

    if (ctx->error != NO_ERROR) {
        TRACEF("%s: encountered error (%d)\n", __func__, ctx->error);
        return ctx->error;
    }

    return dmaimporter_reply_caller(ctx);
}

static int dmaimporter_handle_connect(const struct ktipc_port* port,
                                      struct handle* chan,
                                      const struct uuid* peer,
                                      void** ctx_p) {
    struct dmaimporter_chan_ctx* ctx = calloc(1, sizeof(*ctx));
    if (!ctx) {
        TRACEF("%s: failed to allocate context\n", __func__);
        return ERR_NO_MEMORY;
    }

    ctx->chan = chan;
    *ctx_p = ctx;

    return NO_ERROR;
}

static void dmaimporter_handle_channel_cleanup(void* ctx_v) {
    struct dmaimporter_chan_ctx* ctx = ctx_v;
    if (ctx->res_handle[0] != NULL) {
        /*
         * We kept the handle alive because we were trying to send it over a
         * retry but now we are closing the connection. Free the handle.
         */
        handle_close(ctx->res_handle[0]);
        ctx->res_handle[0] = NULL;
    }

    free(ctx);
}

static int dmaimporter_handle_send_unblocked(const struct ktipc_port* port,
                                             struct handle* chan,
                                             void* ctx_v) {
    struct dmaimporter_chan_ctx* ctx = ctx_v;

    if (ctx->error) {
        return ctx->error;
    }

    ctx->send_blocked = false;

    return dmaimporter_reply_caller(ctx);
}

const static struct ktipc_srv_ops dmaimporter_srv_ops = {
        .on_connect = dmaimporter_handle_connect,
        .on_message = dmaimporter_handle_msg,
        .on_channel_cleanup = dmaimporter_handle_channel_cleanup,
        .on_send_unblocked = dmaimporter_handle_send_unblocked,
};

const static struct ktipc_port_acl dmaimporter_srv_port_acl = {
        .flags = IPC_PORT_ALLOW_TA_CONNECT,
        .uuids = NULL,
        .uuid_num = 0,
        .extra_data = NULL,
};

const static struct ktipc_port dmaimporter_srv_port = {
        .name = DMAIMPORTER_SRV_NAME,
        .uuid = &kernel_uuid,
        .msg_max_size = MAX_DMAIMPORTER_MSG_SIZE,
        .msg_queue_len = 1,
        .acl = &dmaimporter_srv_port_acl,
        .priv = NULL,
};

static struct ktipc_server dmaimporter_ktipc_server =
        KTIPC_SERVER_INITIAL_VALUE(dmaimporter_ktipc_server,
                                   "dmaimporter_ktipc_server");

static void dmaimporter_ktipc_server_init(uint lvl) {
    int rc;

    /* Initializing secure buffer range in pkvm */
    struct mem_range range;
    rc = initialize_range(&range, SECURE_BUFFER_RANGE_START,
                          SECURE_BUFFER_RANGE_SIZE);
    if (rc < 0) {
        panic("Failed (%d) to initialize range\n", rc);
    }
    rc = secure_buffer_initialize_pkvm(&range);
    if (rc < 0) {
        panic("Failed (%d) to initialize secure buffers\n", rc);
    }

    rc = ktipc_server_start(&dmaimporter_ktipc_server);
    if (rc < 0) {
        panic("Failed (%d) to start dma importer server\n", rc);
    }

    rc = ktipc_server_add_port(&dmaimporter_ktipc_server, &dmaimporter_srv_port,
                               &dmaimporter_srv_ops);
    if (rc < 0) {
        panic("Failed (%d) to create dma importer service port\n", rc);
    }
}

LK_INIT_HOOK(dmaimporter_ktipc_server_init,
             dmaimporter_ktipc_server_init,
             LK_INIT_LEVEL_APPS - 1)
