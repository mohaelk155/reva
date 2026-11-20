// Fixture para ELF (Android/Linux .so) y PE (Windows .dll): mismo código que Audit
// en C puro: XOR oculto, tabla de punteros (relocaciones), imports por PLT/IAT.
typedef __SIZE_TYPE__ size_t;
typedef unsigned char u8;
#ifdef _WIN32
#define EXPORT __declspec(dllexport)
__declspec(dllimport) size_t strlen(const char *);
__declspec(dllimport) void *malloc(size_t);
__declspec(dllimport) int printf(const char *, ...);
#else
#define EXPORT __attribute__((visibility("default")))
size_t strlen(const char *);
void *malloc(size_t);
int printf(const char *, ...);
#endif

static const u8 kHidden[] = {0x32, 0x2e, 0x2e, 0x2a, 0x29, 0x60, 0x75, 0x75, 0x29, 0x3f, 0x39, 0x28, 0x3f, 0x2e, 0x74, 0x3f, 0x22, 0x3b, 0x37, 0x2a, 0x36, 0x3f, 0x74, 0x39, 0x35, 0x37};
const char *kEndpoint = "https://api.native-demo.com/v1/license/check";

EXPORT __attribute__((noinline)) void xor_decrypt(char *out, const u8 *in, int n, u8 key) {
    for (int i = 0; i < n; i++) out[i] = (char)(in[i] ^ key);
    out[n] = 0;
}

__attribute__((noinline)) static int op_add(int a, int b) { return a + b; }
__attribute__((noinline)) static int op_mul(int a, int b) { return a * b; }
__attribute__((noinline)) static int op_xor(int a, int b) { return a ^ b; }
int (*const kOps[])(int, int) = {op_add, op_mul, op_xor};

EXPORT int compute(int which, int a, int b) { return kOps[which % 3](a, b); }

EXPORT int check_license(const char *key) {
    char url[32];
    xor_decrypt(url, kHidden, 26, 0x5a);
    size_t n = strlen(key);
    char *buf = (char *)malloc(n + 1);
    for (size_t i = 0; i <= n; i++) buf[i] = key[i];
    printf("%s %s %s\n", url, kEndpoint, buf);
    return n == 16 ? compute(1, (int)n, 3) : -1;
}
