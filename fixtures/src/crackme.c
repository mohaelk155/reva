#include <stdio.h>
#include <string.h>
#include <stdlib.h>
/* crackme de prueba: la clave válida es la suma ponderada del nombre */
static unsigned keygen(const char *name) {
    unsigned h = 0x1337;
    for (size_t i = 0; name[i]; i++) h = (h * 31u + (unsigned char)name[i] * (unsigned)(i + 1)) ^ 0xA5u;
    return h % 1000000u;
}
int main(int argc, char **argv) {
    char name[64] = {0};
    unsigned key = 0;
    printf("Nombre: "); fflush(stdout);
    if (!fgets(name, sizeof name, stdin)) return 2;
    name[strcspn(name, "\n")] = 0;
    printf("Clave: "); fflush(stdout);
    if (scanf("%u", &key) != 1) return 2;
    FILE *f = fopen("intentos.log", "a");
    if (f) { fprintf(f, "%s %u\n", name, key); fclose(f); }
    if (key == keygen(name)) { puts("ACCESO CONCEDIDO"); return 0; }
    puts("CLAVE INCORRECTA"); return 1;
}
