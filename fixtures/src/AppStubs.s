// Fuerza a lld a sintetizar __objc_stubs (objc_msgSend$sel), como Xcode moderno.
        .section __TEXT,__text,regular,pure_instructions
        .globl _call_via_selector_stubs
        .p2align 2
_call_via_selector_stubs:
        stp     x29, x30, [sp, #-16]!
        bl      "_objc_msgSend$beginInitialValidation"
        bl      "_objc_msgSend$lockOut"
        ldp     x29, x30, [sp], #16
        ret
