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
#pragma once

#include <lk/compiler.h>
#include <stdbool.h>
#include <stddef.h>
#include <uapi/trusty_peer_id.h>

__BEGIN_CDECLS

/**
 * trusty_peer_id_copy() - Copies a &struct trusty_peer_id into a
 * &struct trusty_peer_id_storage after checking for overflow.
 *
 * @dst:         A possibly-uninitialized &struct trusty_peer_id_storage to copy
 *               into.
 * @dst_len_out: On success, the length of the peer ID copied (so, same as
 *               @src_len).
 * @src:         The &struct trusty_peer_id to copy from.
 * @src_len:     The length of the @src peer ID.
 *
 * Return: true if successful, false if @src was too large to fit in @dst.
 */
bool trusty_peer_id_copy(struct trusty_peer_id_storage* dst,
                         size_t* dst_len_out,
                         const struct trusty_peer_id* src,
                         size_t peer_id_len);

__END_CDECLS
