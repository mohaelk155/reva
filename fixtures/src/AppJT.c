// Jump table real (compilar con -mllvm -aarch64-min-jump-table-entries=4).
extern int puts(const char*); extern int printf(const char*, ...);
extern void sink(int);
__attribute__((noinline)) int dispatch(int op, int a, int b) {
    switch (op) {
    case 0: sink(a + b); break;
    case 1: sink(a - b); break;
    case 2: sink(a * b); break;
    case 3: sink(a / (b | 1)); break;
    case 4: sink(a ^ b); break;
    case 5: sink(a & b); break;
    case 6: sink(a | b); break;
    case 7: sink(a << (b & 7)); break;
    case 8: sink(a >> (b & 7)); break;
    case 9: puts("nine"); break;
    case 10: printf("ten %d\n", a); break;
    case 11: sink(-a); break;
    default: return -1;
    }
    return op * 3;
}
