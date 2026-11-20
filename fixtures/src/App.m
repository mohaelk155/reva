// Fixture "App": código realista para la Iteración 2 (funciones, xrefs,
// strings, CFStrings, objc_msgSend, switch/jump table, noreturn).
typedef signed char BOOL;
typedef struct objc_object *id;
typedef unsigned long size_t;
extern int printf(const char *, ...);
extern int puts(const char *);
extern void abort(void) __attribute__((noreturn));
extern void exit(int) __attribute__((noreturn));
extern void *malloc(size_t);
extern int strcmp(const char *, const char *);

@interface NSObject { id isa; } + (id)alloc; - (id)init; + (id)new; @end
@interface NSString : NSObject @end

static const char *kEndpoint = "https://api.example.com/v1/validate";
static const char *kConfigPath = "/var/mobile/Library/Preferences/com.example.app.plist";
const char kSecretB64[] = "c2VjcmV0LWtleS0xMjM0NTY3ODkwYWJjZGVm";
static int gCounter;
void sink(int v) { gCounter += v; }

__attribute__((noinline, noreturn)) static void fatal(const char *why) {
    printf("FATAL: %s\n", why);
    abort();
}

__attribute__((noinline)) int classify(int code) {
    switch (code) {
    case 0: return puts("ok");
    case 1: return puts("retry");
    case 2: return puts("denied");
    case 3: return puts("expired");
    case 4: return puts("banned");
    case 5: return puts("maintenance");
    case 6: return puts("update-required");
    default: return printf("unknown code %d\n", code);
    }
}

__attribute__((noinline)) int checksum(const unsigned char *p, int n) {
    int s = 0x5a;
    for (int i = 0; i < n; i++) s = (s * 31) ^ p[i];
    return s;
}

__attribute__((noinline)) int helper_thunk(int x) { return classify(x); }

@protocol Validator
- (BOOL)validate:(id)token;
@end

@interface NetworkClient : NSObject
+ (instancetype)shared;
- (void)sendRequest:(const char *)path;
- (id)fetchConfig;
@end

@implementation NetworkClient
+ (instancetype)shared { static id s; if (!s) s = [[self alloc] init]; return s; }
- (void)sendRequest:(const char *)path {
    printf("POST %s%s\n", kEndpoint, path);
    gCounter++;
}
- (id)fetchConfig {
    if (strcmp(kConfigPath, "") == 0) fatal("no config");
    return @"{\"mode\":\"strict\",\"ttl\":3600}";
}
@end

@interface AuthGateViewController : NSObject <Validator> {
    int _attempts;
    id _handler;
}
- (instancetype)initWithUnlockHandler:(id)h;
- (void)beginInitialValidation;
- (BOOL)validate:(id)token;
- (void)lockOut;
@end

@implementation AuthGateViewController
- (instancetype)initWithUnlockHandler:(id)h {
    self = [super init];
    if (self) { _handler = h; _attempts = 0; }
    return self;
}
- (void)beginInitialValidation {
    NetworkClient *c = [NetworkClient shared];
    [c sendRequest:"/session"];
    id cfg = [c fetchConfig];
    if (![self validate:cfg]) [self lockOut];
    classify(_attempts);
}
- (BOOL)validate:(id)token {
    _attempts++;
    if (_attempts > 3) return 0;
    return checksum((const unsigned char *)kSecretB64, 16) != 0;
}
- (void)lockOut {
    puts("Too many attempts, locking out");
    exit(3);
}
@end

int main(int argc, char **argv) {
    AuthGateViewController *g = [[AuthGateViewController alloc] initWithUnlockHandler:0];
    [g beginInitialValidation];
    if (argc > 5) fatal("bad args");
    return helper_thunk(argc);
}
