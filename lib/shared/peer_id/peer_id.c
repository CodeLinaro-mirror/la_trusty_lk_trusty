/*
 * Copyright (c) 2025, Google, Inc. All rights reserved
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
#include <lib/trusty/uuid.h>
#include <stdbool.h>
#include <stddef.h>
#include <string.h>
#include <uapi/trusty_peer_id.h>

bool trusty_peer_id_copy(struct trusty_peer_id_storage* dst,
                         size_t* dst_len_out,
                         const struct trusty_peer_id* src,
                         size_t src_len) {
    static const struct trusty_peer_id_storage zero;
    memset((void*)&zero, 0, sizeof(zero));
    assert(memcmp(dst, &zero, sizeof(zero)) == 0);

    if (src_len > sizeof(struct trusty_peer_id_storage))
        return false;

    memcpy((void*)dst, src, src_len);
    *dst_len_out = src_len;
    return true;
}
