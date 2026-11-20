// Fixture "SwiftDemo": lo que emite swiftc para un módulo pequeño, escrito a
// mano (no hay swiftc en Linux): símbolos con mangling Swift 5 y metadatos
// __swift5_types / __swift5_fieldmd / __swift5_protos / __swift5_proto /
// __swift5_reflstr con punteros relativos, como en un binario real.
//
//   module Demo
//   protocol Securable {}
//   final class Vault: Securable { var key: String; var attempts: Int
//                                  func unlock(_: String) -> Bool; func reset() }
//   struct Config { let endpoint: String; var retries: Int; var debug: Bool; var proxy: String? }
//   enum Mode { case online(Config), offline }

        .section __TEXT,__text,regular,pure_instructions
        .p2align 2
        .globl _main
_main:
        stp x29, x30, [sp, #-16]!
        mov x29, sp
        bl "_$s4Demo5VaultCMa"
        adrp x0, l_secret@PAGE
        add x0, x0, l_secret@PAGEOFF
        bl "_$s4Demo5VaultC6unlockySbSSF"
        bl "_$s4Demo5VaultC5resetyyF"
        bl "_$s4Demo6ConfigV7defaultACvgZ"
        mov w0, #0
        ldp x29, x30, [sp], #16
        ret

        .p2align 2
        .globl "_$s4Demo5VaultCMa"
"_$s4Demo5VaultCMa":                       // type metadata accessor for Demo.Vault
        adrp x0, l_vault_md@PAGE
        add x0, x0, l_vault_md@PAGEOFF
        ret

        .p2align 2
        .globl "_$s4Demo5VaultC6unlockySbSSF"
"_$s4Demo5VaultC6unlockySbSSF":            // Demo.Vault.unlock(Swift.String) -> Swift.Bool
        ldrb w8, [x0]
        cmp w8, #0x6b
        cset w0, eq
        ret

        .p2align 2
        .globl "_$s4Demo5VaultC5resetyyF"
"_$s4Demo5VaultC5resetyyF":                // Demo.Vault.reset() -> ()
        mov x0, #0
        ret

        .p2align 2
        .globl "_$s4Demo6ConfigV7defaultACvgZ"
"_$s4Demo6ConfigV7defaultACvgZ":           // static Demo.Config.default.getter
        adrp x0, l_endpoint@PAGE
        add x0, x0, l_endpoint@PAGEOFF
        mov x1, #3
        ret

// ---------------------------------------------------------------- strings
        .section __TEXT,__cstring,cstring_literals
l_secret:   .asciz "k3y-swift-demo"
l_endpoint: .asciz "https://swift.example.com/api"
l_n_demo:   .asciz "Demo"
l_n_vault:  .asciz "Vault"
l_n_config: .asciz "Config"
l_n_mode:   .asciz "Mode"
l_n_secur:  .asciz "Securable"

        .section __TEXT,__swift5_reflstr
l_f_key:      .asciz "key"
l_f_attempts: .asciz "attempts"
l_f_endpoint: .asciz "endpoint"
l_f_retries:  .asciz "retries"
l_f_debug:    .asciz "debug"
l_f_proxy:    .asciz "proxy"
l_f_online:   .asciz "online"
l_f_offline:  .asciz "offline"

        .section __TEXT,__swift5_typeref
l_t_SS:     .asciz "SS"
l_t_Si:     .asciz "Si"
l_t_Sb:     .asciz "Sb"
l_t_SSSg:   .asciz "SSSg"
l_t_vault:  .asciz "4Demo5VaultC"
l_t_config: .asciz "4Demo6ConfigV"
l_t_mode:   .asciz "4Demo4ModeO"
        .byte 0

// ---------------------------------------------------------------- descriptores
        .section __TEXT,__const
        .p2align 2
l_module:                                   // module descriptor
        .long 0x00000000                    // flags: kind 0 (module)
        .long 0                             // parent
        .long l_n_demo - .                  // name

        .p2align 2
l_proto_secur:                              // protocol descriptor
        .long 0x00030043                    // kind 3 (protocol), unique
        .long l_module - .
        .long l_n_secur - .
        .long 0                             // NumRequirementsInSignature
        .long 0                             // NumRequirements
        .long 0                             // AssociatedTypeNames

        .p2align 2
        .globl "_$s4Demo5VaultCMn"
"_$s4Demo5VaultCMn":                        // nominal type descriptor for Demo.Vault
        .long 0x80000050                    // kind 16 (class), unique, hasVTable
        .long l_module - .
        .long l_n_vault - .
        .long "_$s4Demo5VaultCMa" - .       // access function
        .long l_fd_vault - .                // fields
        .long 0                             // superclass type
        .long 2                             // metadata negative size
        .long 12                            // metadata positive size
        .long 4                             // NumImmediateMembers
        .long 2                             // NumFields
        .long 10                            // FieldOffsetVectorOffset
        .long 12                            // VTableOffset
        .long 2                             // VTableSize
        .long 0x00000010                    // method: kind method, instance
        .long "_$s4Demo5VaultC6unlockySbSSF" - .
        .long 0x00000010
        .long "_$s4Demo5VaultC5resetyyF" - .

        .p2align 2
        .globl "_$s4Demo6ConfigVMn"
"_$s4Demo6ConfigVMn":                       // nominal type descriptor for Demo.Config
        .long 0x00000051                    // kind 17 (struct), unique
        .long l_module - .
        .long l_n_config - .
        .long 0
        .long l_fd_config - .
        .long 4                             // NumFields
        .long 2                             // FieldOffsetVectorOffset

        .p2align 2
        .globl "_$s4Demo4ModeOMn"
"_$s4Demo4ModeOMn":                         // nominal type descriptor for Demo.Mode
        .long 0x00000052                    // kind 18 (enum), unique
        .long l_module - .
        .long l_n_mode - .
        .long 0
        .long l_fd_mode - .
        .long 1                             // NumPayloadCases
        .long 1                             // NumEmptyCases

// ---------------------------------------------------------------- campos
        .section __TEXT,__swift5_fieldmd
        .p2align 2
l_fd_vault:
        .long l_t_vault - .
        .long 0                             // superclass
        .short 1                            // kind: class
        .short 12                           // FieldRecordSize
        .long 2
        .long 2                             // var
        .long l_t_SS - .
        .long l_f_key - .
        .long 2
        .long l_t_Si - .
        .long l_f_attempts - .
l_fd_config:
        .long l_t_config - .
        .long 0
        .short 0                            // struct
        .short 12
        .long 4
        .long 0                             // let
        .long l_t_SS - .
        .long l_f_endpoint - .
        .long 2
        .long l_t_Si - .
        .long l_f_retries - .
        .long 2
        .long l_t_Sb - .
        .long l_f_debug - .
        .long 2
        .long l_t_SSSg - .
        .long l_f_proxy - .
l_fd_mode:
        .long l_t_mode - .
        .long 0
        .short 3                            // enum
        .short 12
        .long 2
        .long 0
        .long l_t_config - .
        .long l_f_online - .
        .long 0
        .long 0                             // caso sin payload
        .long l_f_offline - .

// ---------------------------------------------------------------- registros
        .section __TEXT,__swift5_types
        .p2align 2
        .long "_$s4Demo5VaultCMn" - .
        .long "_$s4Demo6ConfigVMn" - .
        .long "_$s4Demo4ModeOMn" - .

        .section __TEXT,__swift5_protos
        .p2align 2
        .long l_proto_secur - .

        .section __TEXT,__swift5_proto
        .p2align 2
        .long l_conf_vault - .

        .section __TEXT,__const
        .p2align 2
l_conf_vault:                               // protocol conformance Vault: Securable
        .long l_proto_secur - .             // protocol
        .long "_$s4Demo5VaultCMn" - .       // type (direct descriptor)
        .long l_wt_vault - .                // witness table pattern
        .long 0                             // flags

        .section __DATA,__data
        .p2align 3
l_vault_md:
        .quad 0, 0, 0, 0
l_wt_vault:
        .quad "_$s4Demo5VaultCMn"
