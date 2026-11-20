#!/usr/bin/env python3
"""Genera Stress.m: muchas clases/métodos para forzar cadenas de fixups en
muchas páginas, superclases externas y categorías sobre clases externas."""
import random
random.seed(1337)
N = 600
out = ["typedef signed char BOOL; typedef struct objc_object *id;",
       "extern int printf(const char *, ...);",
       "@interface NSObject { id isa; } + (id)alloc; - (id)init; @end",
       "@interface NSString : NSObject @end",
       "@protocol Pingable - (void)ping; @end"]
for i in range(N):
    sup = "NSObject" if i % 7 == 0 or i == 0 else f"Cls{random.randrange(0, i)}"
    nm = random.randint(1, 14)
    proto = " <Pingable>" if i % 11 == 0 else ""
    out.append(f"@interface Cls{i} : {sup}{proto} {{ int _v{i}; id _o{i}; }} @property (nonatomic) int p{i}; @end")
    out.append(f"@implementation Cls{i}")
    for m in range(nm):
        out.append(f"- (int)m{i}_{m}:(int)a {{ return a + {i * 31 + m} + _v{i}; }}")
    if i % 5 == 0:
        out.append(f"+ (void)load {{ printf(\"Cls{i}\\n\"); }}")
    if proto:
        out.append("- (void)ping { }")
    out.append(f'+ (const char *)tag{i} {{ return "tag-{i}-https://h{i}.example.net/api"; }}')
    out.append("@end")
for i in range(0, N, 50):
    out.append(f"@interface NSString (Ext{i}) - (int)ext{i}; @end @implementation NSString (Ext{i}) - (int)ext{i} {{ return {i}; }} @end")
    out.append(f"@interface Cls{i} (Over) - (int)m{i}_0:(int)a; @end @implementation Cls{i} (Over) - (int)m{i}_0:(int)a {{ return -a; }} @end")
open("Stress.m", "w").write("\n".join(out) + "\n")
