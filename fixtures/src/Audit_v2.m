// Fixture "Audit" (Iteración 5): código de ejemplo que reproduce los patrones
// que buscan las 14 etapas de ANALIZAR TODO. Todo es inofensivo: las funciones
// existen solo para que el binario contenga esos patrones.
typedef signed char BOOL;
typedef struct objc_object *id;
typedef struct objc_selector *SEL;
typedef void (*IMP)(void);
typedef struct objc_method *Method;
typedef unsigned long size_t;
typedef int int32_t;
typedef unsigned char uint8_t;
typedef unsigned int uint32_t;

extern int printf(const char *, ...);
extern void *dlopen(const char *, int);
extern void *dlsym(void *, const char *);
extern int sysctlbyname(const char *, void *, size_t *, void *, size_t);
extern int mprotect(void *, size_t, int);
extern uint32_t _dyld_image_count(void);
extern const char *_dyld_get_image_name(uint32_t);
extern int access(const char *, int);
extern Method class_getInstanceMethod(id, SEL);
extern void method_exchangeImplementations(Method, Method);
extern id objc_getClass(const char *);
extern SEL sel_registerName(const char *);
extern int CCCrypt(int, int, int, const void *, size_t, const void *, const void *, size_t, void *, size_t, size_t *);
extern int CC_SHA256(const void *, unsigned, unsigned char *);
extern int SecItemAdd(id, id *);
extern int SecItemCopyMatching(id, id *);
extern int SecTrustEvaluateWithError(id, id *);
extern id SecTrustCopyKey(id);
extern int sqlite3_open(const char *, void **);
extern int socket(int, int, int);
extern int connect(int, const void *, unsigned);
extern int getaddrinfo(const char *, const char *, const void *, void **);

@interface NSObject { id isa; } + (id)alloc; - (id)init; @end
@interface NSString : NSObject @end
@interface NSUserDefaults : NSObject
+ (id)standardUserDefaults;
- (void)setObject:(id)o forKey:(id)k;
- (id)objectForKey:(id)k;
@end
@interface NSURLSession : NSObject
+ (id)sharedSession;
- (id)dataTaskWithRequest:(id)r completionHandler:(id)h;
@end
@interface NSURL : NSObject + (id)URLWithString:(id)s; @end
@interface NSMutableURLRequest : NSObject
+ (id)requestWithURL:(id)u;
- (void)setHTTPMethod:(id)m;
- (void)setValue:(id)v forHTTPHeaderField:(id)f;
@end
@interface NSKeyedArchiver : NSObject + (id)archivedDataWithRootObject:(id)o requiringSecureCoding:(BOOL)b error:(id *)e; @end

// ---------- Etapa 9: constantes y material criptográfico ----------
// S-box de AES (primeras 32 entradas bastan para el fingerprint)
const uint8_t kAesSbox[32] = {
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0};
// Constantes K de SHA-256
const unsigned int kSha256K[8] = {0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5};
// Clave AES-256 embebida (alta entropía)
const uint8_t kEmbeddedKey[32] = {0x11, 0x22, 0xc1, 0x58, 0x7e, 0x02, 0xd4, 0xb9, 0x61, 0xee, 0x13, 0x8c, 0x47, 0xf5, 0x2a, 0x90,
                                   0xbd, 0x06, 0x7f, 0xc3, 0x58, 0xe1, 0x24, 0x9a, 0x3b, 0xd8, 0x6c, 0x15, 0xa7, 0x4e, 0xf2, 0x81};
const uint8_t kIV[16] = {0x10, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc, 0xfe, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef};
const char *kPublicKeyPem = "-----BEGIN PUBLIC KEY-----\nMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEexample";
const char *kOpenSSLVersion = "OpenSSL 1.1.1w  11 Sep 2023";
const char *kPin = "sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

// ---------- Etapa 8: recurso embebido (cabecera PNG) ----------
const uint8_t kEmbeddedPng[24] = {0x89, 'P', 'N', 'G', '\r', '\n', 0x1a, '\n', 0, 0, 0, 13, 'I', 'H', 'D', 'R', 0, 0, 0, 16, 0, 0, 0, 16};
const char *kBlob = "eyJ1c2VyIjoiZGVtbyIsInJvbGUiOiJhZG1pbiIsImV4cCI6MTk5OTk5OTk5OX0=";

// ---------- Etapa 13: sección custom con punteros y datos mezclados ----------
static int vA = 1, vB = 2;
__attribute__((section("__DATA,__vdata"), used)) static const void *kInterleaved[6] = {&vA, (void *)0x1337, &vB, (void *)0xdeadbeef, &vA, (void *)0x42};

// String "oculta": cifrada con XOR 0x5A, se descifra en tiempo de ejecución.
static const uint8_t kHiddenUrl[] = {0x32, 0x2e, 0x2e, 0x2a, 0x29, 0x60, 0x75, 0x75, 0x29, 0x3f, 0x39, 0x28, 0x3f, 0x2e, 0x74, 0x3f, 0x22, 0x3b, 0x37, 0x2a, 0x36, 0x3f, 0x74, 0x39, 0x35, 0x37, 0};

__attribute__((noinline)) int telemetry_v2(int x) {
    int acc = 0;
    for (int i = 0; i < x; i++) acc = acc * 31 + i;
    return acc ^ 0x2545;
}

__attribute__((noinline)) void xor_decrypt(char *out, const uint8_t *in, int n, uint8_t key) {
    for (int i = 0; i < n; i++) out[i] = (char)(in[i] ^ key);
}

// ---------- Etapa 13: control-flow flattening (máquina de estados) ----------
extern void sink(int);
__attribute__((noinline)) int flattened(int x) {
    int state = 7, acc = x;
    while (1) {
        switch (state) {
        case 0: acc += 3; state = 5; break;
        case 1: acc ^= 0x55; state = 9; break;
        case 2: acc *= 7; state = 1; break;
        case 3: acc -= 11; state = 2; break;
        case 4: sink(acc); state = 3; break;
        case 5: acc <<= 1; state = 4; break;
        case 6: acc |= 0x100; state = 0; break;
        case 7: acc += 1; state = 6; break;
        case 8: acc &= 0xffff; state = 10; break;
        case 9: acc += 99; state = 8; break;
        case 10: return acc;
        default: state = 10; break;
        }
    }
}

// Predicado opaco: siempre falso, protege un bloque muerto.
__attribute__((noinline)) int opaque(int x) {
    volatile int y = 0;
    int z = 2;
    if ((z * (z + 1)) % 2 != 0) { y = x * 7331; }
    if (x > 1000) { y += x >> 3; }
    return x + y;
}

// ---------- Etapa 12: alteraciones de control y anti-debug ----------
__attribute__((noinline)) int anti_debug(void) {
    int traced = 0;
    size_t sz = sizeof(traced);
    sysctlbyname("kern.proc.pid", &traced, &sz, 0, 0);
    void *h = dlopen("/usr/lib/libSystem.B.dylib", 2);
    int (*pt)(int, int, void *, int) = (int (*)(int, int, void *, int))dlsym(h, "ptrace");
    if (pt) pt(31 /* PT_DENY_ATTACH */, 0, 0, 0);
    for (uint32_t i = 0; i < _dyld_image_count(); i++) {
        const char *n = _dyld_get_image_name(i);
        if (n && (printf("%s", n) < 0)) return 1;
    }
    if (access("/Applications/Cydia.app", 0) == 0 || access("/usr/sbin/sshd", 0) == 0 || access("/var/jb/usr/lib/libellekit.dylib", 0) == 0) return 2;
    if (dlsym(h, "frida_agent_main") || dlsym(h, "MSHookFunction")) return 3;
    mprotect((void *)0x100000000, 0x4000, 7);
    return traced;
}

extern void inline_syscall_exit(void);
extern int thunk_a(int);
extern int udf_trick(int);

@interface Swizzler : NSObject
+ (void)load;
- (void)originalMethod;
- (void)replacementMethod;
@end
@implementation Swizzler
+ (void)load {
    id cls = objc_getClass("Swizzler");
    Method a = class_getInstanceMethod(cls, sel_registerName("originalMethod"));
    Method b = class_getInstanceMethod(cls, sel_registerName("replacementMethod"));
    method_exchangeImplementations(a, b);
}
- (void)originalMethod { printf("original\n"); }
- (void)replacementMethod { printf("replacement\n"); }
@end

// ---------- Etapas 9–11: cripto, red, persistencia ----------
@interface SecureStore : NSObject
- (void)saveToken:(id)token;
- (id)loadToken;
- (int)encrypt:(const void *)data length:(size_t)len out:(void *)out;
- (void)rememberUser:(id)user;
- (void)wipeAll;
@end
@implementation SecureStore
- (void)saveToken:(id)token {
    id result = 0;
    SecItemAdd(token, &result);
}
- (id)loadToken {
    id result = 0;
    SecItemCopyMatching(self, &result);
    return result;
}
- (int)encrypt:(const void *)data length:(size_t)len out:(void *)out {
    size_t moved = 0;
    unsigned char digest[32];
    CC_SHA256(data, (unsigned)len, digest);
    return CCCrypt(0, 0, 1, kEmbeddedKey, 32, kIV, data, len, out, len + 16, &moved);
}
- (void)wipeAll {
    id result = 0;
    SecItemCopyMatching(0, &result);
    sqlite3_open("/var/mobile/Containers/Data/Application/wipe.flag", 0);
}
- (void)rememberUser:(id)user {
    [[NSUserDefaults standardUserDefaults] setObject:user forKey:@"last_user_id"];
    [NSKeyedArchiver archivedDataWithRootObject:user requiringSecureCoding:1 error:0];
    void *db = 0;
    sqlite3_open("/var/mobile/Containers/Data/Application/cache.sqlite", &db);
}
@end

@interface ApiClient : NSObject
- (void)login:(id)user;
- (void)URLSession:(id)s didReceiveChallenge:(id)c completionHandler:(id)h;
- (void)rawSocket;
@end
@implementation ApiClient
- (void)login:(id)user {
    id url = [NSURL URLWithString:@"https://api.audit-demo.com/v3/auth/login"];
    id req = [NSMutableURLRequest requestWithURL:url];
    [req setHTTPMethod:@"POST"];
    [req setValue:@"application/json" forHTTPHeaderField:@"Content-Type"];
    [req setValue:@"AuditDemo/2.5 (iPhone; iOS 17.2)" forHTTPHeaderField:@"User-Agent"];
    [[NSURLSession sharedSession] dataTaskWithRequest:req completionHandler:0];
}
- (void)URLSession:(id)s didReceiveChallenge:(id)c completionHandler:(id)h {
    id err = 0;
    SecTrustEvaluateWithError(c, &err);
    SecTrustCopyKey(c);
    printf("%s\n", kPin);
}
- (void)rawSocket {
    void *res = 0;
    getaddrinfo("telemetry.audit-demo.net", "8443", 0, &res);
    int s = socket(2, 1, 0);
    connect(s, res, 16);
    printf("fallback 203.0.113.77:9001 wss://ws.audit-demo.com/live\n");
}
@end

void sink(int v) { (void)v; }

int main(int argc, char **argv) {
    argc += telemetry_v2(argc);
    char buf[64];
    xor_decrypt(buf, kHiddenUrl, 26, 0x5a);
    printf("%s %d %d %d\n", buf, flattened(argc), opaque(argc), anti_debug());
    printf("%p %p %p %p %p %s %s\n", kAesSbox, kSha256K, kEmbeddedPng, kPublicKeyPem, kInterleaved, kOpenSSLVersion, kBlob);
    if (argc > 9) inline_syscall_exit();
    if (argc > 20) printf("%d %d", thunk_a(argc), udf_trick(argc));
    return 0;
}
