/*
 * Copyright (c) 2018 Intel Corporation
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

#include <asm.h>

#define SYSCALL_ENTRY_SIZE    0x08

FUNCTION (x86_syscall)
    /* switch to kernel gs */
    swapgs

    sti

    /* Check if syscall index (%rax) is in range */
    cmp $nr_syscalls, %rax
    jae .Lundefined_syscall

    /* Load entry from syscall table */
    movq syscall_table(,%rax,SYSCALL_ENTRY_SIZE), %rax

    /* Check if syscall entry is NULL */
    test %rax, %rax
    jz .Lundefined_syscall

    /* Call syscall handler now in %rax */
.Lsyscall_addr_ready:
    call *%rax

    /*
     * Clear non-callee saved registers to avoid leaking kernel data to
     * user-space.
     * Skip floating/vector registers since the kernel is not allowed to use
     * them.
     * Skip 3rd and 4th arguments (%rdx and %rcx) since they get overwritten
     * with user-space pointers below.
     */
    xor %edi, %edi /* clear 1st argument/temporary register */
    xor %esi, %esi /* clear 2nd argument/temporary register */
    xor %r8d, %r8d /* clear 5th argument/temporary register */
    xor %r9d, %r9d /* clear 6th argument/temporary register */
    xor %r10d, %r10d /* clear temporary register */
    xor %r11d, %r11d /* clear temporary register */

    movq %rbp, %rcx /* move RIP from sysenter to sysexit register */
    movq %rbx, %rdx /* move RSP from sysenter to sysexit register */

    /*
     * switch to user gs
     * Have to make sure there is no interrupt triggered between swapgs and sysexit instructions,
     * if this happens, GS.base is switch to user level GS.base, but current context is still in
     * kernel level, it leads to get global states failure on current processor.
     */
    cli
    swapgs
    sti

    sysexitq

    /*
     * Use sys_undefined as the syscall handler if the index in %rax is out of
     * range of the syscall table or if %rax is in range, but the entry in the
     * syscall table is NULL.
     */
.Lundefined_syscall:
    movq $sys_undefined, %rax
    jmp .Lsyscall_addr_ready
