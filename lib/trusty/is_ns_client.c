/*
 * Copyright (c) 2014-2015, Google, Inc. All rights reserved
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

#include <lib/trusty/ipc.h>
#include <lib/trusty/peer_id.h>
#include <lib/trusty/uuid.h>
#include <string.h>
#include "trusty_peer_id.h"

/*
 *  Returns true if the peer ID is associated with NS client.
 */
bool is_ns_client(const struct trusty_peer_id* peer_id, size_t peer_id_len) {
    struct trusty_peer_id_uuid* peer_id_uuid;
    switch (peer_id->kind) {
    case TRUSTY_PEER_ID_KIND_UUID:
        assert(peer_id_len == sizeof(struct trusty_peer_id_uuid));
        peer_id_uuid = trusty_peer_id_to_trusty_peer_id_uuid(peer_id);
        return (memcmp((void*)&peer_id_uuid->id, &zero_uuid, sizeof(uuid_t)) ==
                0);
    case TRUSTY_PEER_ID_KIND_VMID_FFA:
        return true;
    default:
        return false;
    }
}
