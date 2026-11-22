/* Keygen reconstruido a partir del crackme (algoritmo de keygen() recuperado por RE). */
#include <stdio.h>
int main(int argc, char **argv) {
    if (argc < 2) return 2;
    const char *name = argv[1];
    unsigned h = 0x1337;
    for (unsigned i = 0; name[i]; i++) h = (h * 31u + (unsigned char)name[i] * (i + 1u)) ^ 0xA5u;
    printf("%u\n", h % 1000000u);
    return 0;
}
