#!/bin/sh
# Regenera los fixtures Mach-O de test. Requiere clang-20 y ld64.lld-20.
set -e
cd "$(dirname "$0")"
OUT=..
CC=clang-20; LD=ld64.lld-20
COMMON="-fobjc-runtime=ios-15.0 -fno-objc-arc -O1 -c -Wno-objc-root-class"
$CC -target arm64-apple-ios15.0  $COMMON Sample.m -o /tmp/s_arm64.o
$CC -target x86_64-apple-macos12.0 -fobjc-runtime=macosx-12.0 -fno-objc-arc -O1 -c -Wno-objc-root-class Sample.m -o /tmp/s_x64.o
L="-platform_version ios 15.0 17.0 -dylib -install_name @rpath/Sample.dylib -undefined dynamic_lookup -no_objc_category_merging"
$LD -arch arm64  $L -fixup_chains    -no_objc_relative_method_lists /tmp/s_arm64.o  -o $OUT/Sample_arm64_chained.dylib
$LD -arch arm64  $L -fixup_chains    -objc_relative_method_lists    /tmp/s_arm64.o  -o $OUT/Sample_arm64_relative.dylib
$LD -arch arm64  $L -no_fixup_chains -no_objc_relative_method_lists /tmp/s_arm64.o  -o $OUT/Sample_arm64_classic.dylib
$LD -arch x86_64 -platform_version macos 12.0 13.0 -dylib -install_name @rpath/Sample.dylib -undefined dynamic_lookup \
    /tmp/s_x64.o -o /tmp/Sample_x64.dylib
llvm-lipo-18 -create $OUT/Sample_arm64_relative.dylib /tmp/Sample_x64.dylib -output $OUT/Sample_fat.dylib
echo ok
# Fixture grande: 600 clases, superclases externas, cadenas en muchas páginas.
python3 gen_stress.py
$CC -target arm64-apple-ios15.0 $COMMON -Wno-objc-protocol-method-implementation Stress.m -o /tmp/stress.o
$LD -arch arm64 $L -fixup_chains -objc_relative_method_lists /tmp/stress.o -o $OUT/Stress_arm64_relative.dylib
$LD -arch arm64 $L -no_fixup_chains -no_objc_relative_method_lists /tmp/stress.o -o $OUT/Stress_arm64_classic.dylib
echo ok-stress
# Fixture "App" (Iteración 2): ejecutable con objc_msgSend, selector stubs,
# CFStrings, switch, noreturn. Variantes: stripped, sin function starts, clásica.
$CC -target arm64-apple-ios15.0 $COMMON App.m -o /tmp/app.o
$CC -target arm64-apple-ios15.0 -c AppStubs.s -o /tmp/appstubs.o
$CC -target arm64-apple-ios15.0 -O2 -mllvm -aarch64-min-jump-table-entries=4 -c AppJT.c -o /tmp/appjt.o
LE="-arch arm64 -platform_version ios 15.0 17.0 -execute -undefined dynamic_lookup"
$LD $LE -fixup_chains -objc_relative_method_lists /tmp/app.o /tmp/appstubs.o /tmp/appjt.o -o $OUT/App_arm64
$LD $LE -no_fixup_chains -no_objc_relative_method_lists /tmp/app.o /tmp/appstubs.o /tmp/appjt.o -o $OUT/App_arm64_classic
$LD $LE -fixup_chains -objc_relative_method_lists -no_function_starts /tmp/app.o /tmp/appstubs.o /tmp/appjt.o -o /tmp/App_nofs
STRIP=$(command -v llvm-strip-20 || command -v llvm-strip-18 || command -v llvm-strip)
$STRIP -x $OUT/App_arm64 -o $OUT/App_arm64_stripped
$STRIP -x /tmp/App_nofs -o $OUT/App_arm64_stripped_nofs
echo ok-app
# Fixture "Audit" (Iteración 5): patrones para las 14 etapas de ANALIZAR TODO.
$CC -target arm64-apple-ios15.0 $COMMON -Wno-incompatible-library-redeclaration -Wno-int-conversion Audit.m -o /tmp/audit.o
$CC -target arm64-apple-ios15.0 -c AuditAsm.s -o /tmp/auditasm.o
$LD $LE -fixup_chains -objc_relative_method_lists /tmp/audit.o /tmp/auditasm.o -o $OUT/Audit_arm64
echo ok-audit
# Fixture "Graphs" (Iteración 7): CFG grande y módulo de llamadas.
$CC -target arm64-apple-ios15.0 -O1 -c Graphs.c -o /tmp/graphs.o
$LD $LE -fixup_chains /tmp/graphs.o -o $OUT/Graphs_arm64
echo ok-graphs
# Fixture "Audit_v2" (Iteración 8): segunda versión de Audit para el diff
# (clave cambiada, URL v3, método nuevo, función nueva al principio, lógica cambiada).
$CC -target arm64-apple-ios15.0 $COMMON -Wno-incompatible-library-redeclaration -Wno-int-conversion Audit_v2.m -o /tmp/audit2.o
$LD $LE -fixup_chains -objc_relative_method_lists /tmp/audit2.o /tmp/auditasm.o -o $OUT/Audit_v2_arm64
echo ok-audit-v2
# Fixtures "Native" (ELF/PE): el mismo código C como .so de Android/Linux
# (ARM64 y x86-64) y como .dll de Windows (ARM64 y x64), sin libc (imports
# resueltos por PLT/IAT contra una msvcrt.lib generada desde msvcrt.def).
for t in aarch64:arm64 x86_64:x86_64; do
  clang -target ${t%%:*}-linux-gnu -O1 -fPIC -shared -nostdlib -fuse-ld=lld Native.c -o $OUT/Native_${t##*:}.so
done
llvm-dlltool -m arm64 -d msvcrt.def -l /tmp/msvcrt_arm64.lib
llvm-dlltool -m i386:x86-64 -d msvcrt.def -l /tmp/msvcrt_x64.lib
clang -target aarch64-pc-windows-msvc -O1 -c Native.c -o /tmp/native_a64.obj
clang -target x86_64-pc-windows-msvc -O1 -c Native.c -o /tmp/native_x64.obj
lld-link /dll /noentry /machine:arm64 /out:$OUT/Native_arm64.dll /tmp/native_a64.obj /tmp/msvcrt_arm64.lib
lld-link /dll /noentry /machine:x64 /out:$OUT/Native_x64.dll /tmp/native_x64.obj /tmp/msvcrt_x64.lib
rm -f $OUT/Native_*.lib
echo ok-native
# Fixture "SwiftDemo": metadatos Swift 5 escritos a mano en ensamblador
# (tipos, campos, vtable, protocolo y conformidad) + símbolos con mangling Swift.
$CC -target arm64-apple-ios15.0 -c SwiftDemo.s -o /tmp/swiftdemo.o
$LD $LE -fixup_chains /tmp/swiftdemo.o -o $OUT/SwiftDemo_arm64
echo ok-swift
