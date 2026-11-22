// Simula la salida de Logos (%hook SpringBoard / %hook SBIconView / %hookf)
typedef void *id; typedef void *SEL;
static void (*_logos_orig$_ungrouped$SpringBoard$applicationDidFinishLaunching$)(id, SEL, id);
__attribute__((used)) void _logos_method$_ungrouped$SpringBoard$applicationDidFinishLaunching$(id self, SEL _cmd, id app) { _logos_orig$_ungrouped$SpringBoard$applicationDidFinishLaunching$(self, _cmd, app); }
__attribute__((used)) int _logos_method$_ungrouped$SBIconView$setLabelHidden$animated$(id self, SEL _cmd, int a, int b) { return a + b; }
__attribute__((used)) int _logos_meta_method$Kabra$KLicense$isValid(id self, SEL _cmd) { return 1; }
__attribute__((used)) int _logos_function$_ungrouped$sysctlbyname(const char *n) { return 0; }
__attribute__((used)) const char *jb = "/var/jb/Library/MobileSubstrate";
extern void MSHookMessageEx(void *c, SEL s, void *i, void **o);
__attribute__((constructor)) static void init(void) { MSHookMessageEx(0, 0, (void*)_logos_method$_ungrouped$SpringBoard$applicationDidFinishLaunching$, (void**)&_logos_orig$_ungrouped$SpringBoard$applicationDidFinishLaunching$); }
