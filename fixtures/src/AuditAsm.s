// Syscall inline (svc #0x80): patrón típico de anti-debug que evita los imports.
        .section __TEXT,__text,regular,pure_instructions
        .globl _inline_syscall_exit
        .p2align 2
_inline_syscall_exit:
        mov     x0, #31          // PT_DENY_ATTACH
        mov     x1, #0
        mov     x2, #0
        mov     x3, #0
        mov     x16, #26         // SYS_ptrace
        svc     #0x80
        ret

// Predicado opaco: w8 siempre es 0, el bloque "dead" nunca se ejecuta.
        .globl _opaque_guard
        .p2align 2
_opaque_guard:
        mov     w8, #0
        cbnz    w8, Ldead
        add     w0, w0, #1
        ret
Ldead:
        mov     w0, #0x1337
        ret

// udf en mitad de una función (dato/trampa embebido entre código vivo).
        .globl _udf_trick
        .p2align 2
_udf_trick:
        cbz     w0, Lskip
        udf     #0x4242
Lskip:
        add     w0, w0, #2
        ret

// Cadena de thunks: _thunk_a → _thunk_b → _thunk_c → _opaque_guard
        .globl _thunk_a
        .p2align 2
_thunk_a:
        b       _thunk_b
        .globl _thunk_b
_thunk_b:
        b       _thunk_c
        .globl _thunk_c
_thunk_c:
        b       _opaque_guard
