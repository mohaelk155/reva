// Fixture ObjC sin SDK: raíz propia para no depender de Foundation.
typedef signed char BOOL;
typedef struct objc_object *id;
typedef struct objc_selector *SEL;

extern int printf(const char *, ...);

@protocol Validator
- (BOOL)validate:(id)token;
@optional
- (void)reset;
@end

__attribute__((objc_root_class))
@interface RootObject { id isa; }
+ (id)alloc;
- (id)init;
@end
@implementation RootObject
+ (id)alloc { return 0; }
- (id)init { return self; }
+ (void)load { printf("load\n"); }
@end

@interface AuthGateViewController : RootObject <Validator> {
    int _attempts;
    id _handler;
    double _timeout;
}
@property (nonatomic) int attempts;
@property (nonatomic, readonly) id handler;
- (id)initWithUnlockHandler:(id)h;
- (void)beginInitialValidation;
- (BOOL)validate:(id)token;
@end

@implementation AuthGateViewController
@synthesize attempts = _attempts;
@synthesize handler = _handler;
- (id)initWithUnlockHandler:(id)h { _handler = h; return self; }
- (void)beginInitialValidation { printf("https://api.example.com/v1/validate\n"); _attempts++; }
- (BOOL)validate:(id)token { return token != 0; }
+ (id)sharedGate { static id g; return g; }
@end

@interface AuthGateViewController (Debug)
- (void)dumpState;
@end
@implementation AuthGateViewController (Debug)
- (void)dumpState { printf("attempts=%d\n", _attempts); }
@end

@interface NetworkClient : RootObject
- (void)sendRequest:(const char *)path;
@end
@implementation NetworkClient
- (void)sendRequest:(const char *)path { printf("POST %s\n", path); }
@end

const char *kSecretHint = "AES-256-CBC";
int helper_add(int a, int b) { return a + b; }
