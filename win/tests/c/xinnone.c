/* XInput with no controller connected, in xinput1_4, xinput1_3 and
   xinput9_1_0: what each exports by name and by ordinal (and which names
   it lacks), and every function with users 0 to 4, 0xFF and 0xFFFFFFFF,
   NULL pointers and bad flags, alone and together, so that it shows which
   error wins: the result, the last error (0x1234 before the call) and
   what was written to the caller's buffers. Then the same after
   XInputEnable(FALSE), without the last errors (which there vary on
   Windows), and XInputGetState and XInputSetState through an import
   library. Ordinals 101 to 109 are left out: OpOS does not have them.
   A host with a controller cannot answer these: the test says so and is
   not compared. The metric is one XInputGetState of an absent user. */
// libs: xinput
#include <windows.h>
#include <xinput.h>
#include <stdio.h>
#include <string.h>
#include <ctype.h>

/* Every function: the x64 calling convention lets a function ignore
   arguments it does not have. */
typedef DWORD (WINAPI *fn)(ULONG_PTR, ULONG_PTR, ULONG_PTR, ULONG_PTR, ULONG_PTR);

static const char *const NAMES[] = {
    "DllMain", "XInputGetState", "XInputSetState", "XInputGetCapabilities", "XInputEnable",
    "XInputGetDSoundAudioDeviceGuids", "XInputGetBatteryInformation", "XInputGetKeystroke",
    "XInputGetAudioDeviceIds",
};
#define COUNT(a) (sizeof(a) / sizeof(a)[0])

static unsigned char a[256], b[256]; /* the caller's buffers */
static UINT na[1], nb[1];            /* and their lengths */
static WORD vib[2] = {100, 200};
static int errors; /* print the last errors */

static void show(const char *name, const void *buf, int size)
{
    const unsigned char *p = buf;
    int n = size;
    while (n && p[n - 1] == 0xCC)
        n--;
    if (!n)
        return;
    printf(" %s=", name);
    for (int i = 0; i < n; i++)
        printf("%02x", p[i]);
}

static void call(const char *what, fn f, const ULONG_PTR *v)
{
    memset(a, 0xCC, sizeof a);
    memset(b, 0xCC, sizeof b);
    memset(na, 0xCC, sizeof na);
    memset(nb, 0xCC, sizeof nb);
    SetLastError(0x1234);
    DWORD r = f(v[0], v[1], v[2], v[3], v[4]);
    DWORD e = GetLastError();
    printf("  %s: %lu", what, r);
    if (errors)
        printf(" error %lx", e);
    show("a", a, sizeof a);
    show("b", b, sizeof b);
    show("na", na, sizeof na);
    show("nb", nb, sizeof nb);
    printf("\n");
}

/* CALL(f, arguments): calls f and prints its arguments as written here. */
#define P(p) ((ULONG_PTR)(p))
#define CALL(f, ...) \
    do { \
        ULONG_PTR v[5] = {__VA_ARGS__}; \
        call(#f "(" #__VA_ARGS__ ")", f, v); \
    } while (0)

static void calls(HMODULE m)
{
    fn state = (fn)GetProcAddress(m, "XInputGetState");
    fn state100 = (fn)GetProcAddress(m, MAKEINTRESOURCEA(100));
    fn set = (fn)GetProcAddress(m, "XInputSetState");
    fn caps = (fn)GetProcAddress(m, "XInputGetCapabilities");
    fn key = (fn)GetProcAddress(m, "XInputGetKeystroke");
    fn battery = (fn)GetProcAddress(m, "XInputGetBatteryInformation");
    fn ids = (fn)GetProcAddress(m, "XInputGetAudioDeviceIds");
    fn guids = (fn)GetProcAddress(m, "XInputGetDSoundAudioDeviceGuids");

    if (state) {
        CALL(state, 0, P(a));
        CALL(state, 1, P(a));
        CALL(state, 2, P(a));
        CALL(state, 3, P(a));
        CALL(state, 4, P(a));
        CALL(state, 0xFF, P(a));
        CALL(state, 0xFFFFFFFF, P(a));
        CALL(state, 0, 0);
        CALL(state, 3, 0);
        CALL(state, 4, 0);
        CALL(state, 0, 1); /* a bad pointer is not looked at */
    }
    if (state100) {
        CALL(state100, 0, P(a));
        CALL(state100, 3, P(a));
        CALL(state100, 4, P(a));
        CALL(state100, 0xFF, P(a));
        CALL(state100, 0xFFFFFFFF, P(a));
        CALL(state100, 0, 0);
        CALL(state100, 4, 0);
    }
    if (set) {
        CALL(set, 0, P(vib));
        CALL(set, 1, P(vib));
        CALL(set, 2, P(vib));
        CALL(set, 3, P(vib));
        CALL(set, 4, P(vib));
        CALL(set, 0xFF, P(vib));
        CALL(set, 0xFFFFFFFF, P(vib));
        CALL(set, 0, 0);
        CALL(set, 4, 0);
        CALL(set, 0, 1);
    }
    if (caps) {
        CALL(caps, 0, 0, P(a));
        CALL(caps, 3, 0, P(a));
        CALL(caps, 0, 1, P(a));
        CALL(caps, 0, 2, P(a));
        CALL(caps, 0, 3, P(a));
        CALL(caps, 0, 0xFFFFFFFF, P(a));
        CALL(caps, 4, 0, P(a));
        CALL(caps, 4, 2, P(a));
        CALL(caps, 0xFF, 1, P(a));
        CALL(caps, 0xFFFFFFFF, 0, P(a));
        CALL(caps, 0, 0, 0);
        CALL(caps, 0, 2, 0);
        CALL(caps, 4, 0, 0);
        CALL(caps, 4, 2, 0);
    }
    if (key) {
        CALL(key, 0, 0, P(a));
        CALL(key, 1, 0, P(a));
        CALL(key, 2, 0, P(a));
        CALL(key, 3, 0, P(a));
        CALL(key, 4, 0, P(a));
        CALL(key, 0xFE, 0, P(a));
        CALL(key, 0xFF, 0, P(a));
        CALL(key, 0xFFFFFFFF, 0, P(a));
        CALL(key, 0, 1, P(a));
        CALL(key, 0, 0xFFFFFFFF, P(a));
        CALL(key, 4, 1, P(a));
        CALL(key, 0xFF, 1, P(a));
        CALL(key, 0, 0, 0);
        CALL(key, 0, 1, 0);
        CALL(key, 4, 0, 0);
        CALL(key, 0xFF, 0, 0);
    }
    if (battery) {
        CALL(battery, 0, 0, P(a));
        CALL(battery, 3, 0, P(a));
        CALL(battery, 0, 1, P(a));
        CALL(battery, 0, 2, P(a));
        CALL(battery, 0, 0xFF, P(a));
        CALL(battery, 0, 0x100, P(a));
        CALL(battery, 4, 0, P(a));
        CALL(battery, 4, 2, P(a));
        CALL(battery, 0xFF, 0, P(a));
        CALL(battery, 0xFFFFFFFF, 0, P(a));
        CALL(battery, 0, 0, 0);
        CALL(battery, 0, 2, 0);
        CALL(battery, 4, 0, 0);
        CALL(battery, 4, 2, 0);
    }
    if (ids) {
        CALL(ids, 0, P(a), P(na), P(b), P(nb));
        CALL(ids, 3, P(a), P(na), P(b), P(nb));
        CALL(ids, 4, P(a), P(na), P(b), P(nb));
        CALL(ids, 0xFF, P(a), P(na), P(b), P(nb));
        CALL(ids, 0xFFFFFFFF, P(a), P(na), P(b), P(nb));
        CALL(ids, 0, 0, P(na), 0, P(nb));
        CALL(ids, 0, P(a), 0, P(b), 0);
        CALL(ids, 0, P(a), 0, P(b), P(nb));
        CALL(ids, 0, P(a), P(na), P(b), 0);
        CALL(ids, 0, 0, P(na), P(b), P(nb));
        CALL(ids, 0, P(a), P(na), 0, P(nb));
        CALL(ids, 0, P(a), P(na), 0, 0);
        CALL(ids, 0, 0, 0, P(b), P(nb));
        CALL(ids, 0, 0, 0, 0, 0);
        CALL(ids, 4, 0, 0, 0, 0);
    }
    if (guids) {
        CALL(guids, 0, P(a), P(b));
        CALL(guids, 3, P(a), P(b));
        CALL(guids, 4, P(a), P(b));
        CALL(guids, 0xFF, P(a), P(b));
        CALL(guids, 0xFFFFFFFF, P(a), P(b));
        CALL(guids, 0, 0, P(b));
        CALL(guids, 0, P(a), 0);
        CALL(guids, 0, 0, 0);
        CALL(guids, 4, 0, P(b));
        CALL(guids, 4, P(a), 0);
        CALL(guids, 4, 0, 0);
    }
}

/* Each name's ordinal, found by comparing the addresses. */
static void exports(HMODULE m)
{
    int named[101] = {0};
    for (int i = 0; i < (int)COUNT(NAMES); i++) {
        FARPROC p = GetProcAddress(m, NAMES[i]);
        printf("  %s:", NAMES[i]);
        for (int o = 1; p && o <= 100; o++)
            if (GetProcAddress(m, MAKEINTRESOURCEA(o)) == p) {
                printf(" %d", o);
                named[o] = 1;
            }
        printf("%s\n", p ? "" : " absent");
    }
    printf("  no name:");
    for (int o = 1; o <= 100; o++)
        if (!named[o] && GetProcAddress(m, MAKEINTRESOURCEA(o)))
            printf(" %d", o);
    printf("\n");
}

static void dll(const char *name)
{
    HMODULE m = LoadLibraryA(name);
    if (!m) {
        DWORD e = GetLastError();
        printf("%s: not loaded, error %lu\n", name, e);
        return;
    }
    char path[MAX_PATH] = "";
    GetModuleFileNameA(m, path, sizeof path);
    char *file = strrchr(path, '\\');
    file = file ? file + 1 : path;
    for (char *c = file; *c; c++)
        *c = (char)tolower((unsigned char)*c);
    printf("%s\n", file);
    exports(m);
    errors = 1;
    calls(m);

    void (WINAPI *enable)(BOOL) = (void (WINAPI *)(BOOL))GetProcAddress(m, "XInputEnable");
    if (!enable)
        return;
    errors = 0;
    enable(FALSE);
    printf(" disabled\n");
    calls(m);
    enable(TRUE);
    printf(" enabled again\n");
    fn state = (fn)GetProcAddress(m, "XInputGetState");
    CALL(state, 0, P(a));
    CALL(state, 4, P(a));
}

/* The fastest of five rounds of 2000 calls. */
static void poll_metric(void)
{
    LARGE_INTEGER f, t0, t1;
    double best = 1e12;
    XINPUT_STATE s;
    DWORD (WINAPI *state)(DWORD, XINPUT_STATE *) =
        (DWORD (WINAPI *)(DWORD, XINPUT_STATE *))GetProcAddress(GetModuleHandleA("xinput1_4.dll"), "XInputGetState");
    if (!state)
        return;
    QueryPerformanceFrequency(&f);
    for (int round = 0; round < 5; round++) {
        QueryPerformanceCounter(&t0);
        for (int i = 0; i < 2000; i++)
            state(0, &s);
        QueryPerformanceCounter(&t1);
        double ns = (double)(t1.QuadPart - t0.QuadPart) * 1e9 / (double)f.QuadPart / 2000;
        if (ns < best)
            best = ns;
    }
    printf("OPOS-METRIC xinput_poll_empty ns=%.0f\n", best);
}

int main(void)
{
    XINPUT_STATE s;
    XINPUT_VIBRATION v = {0, 0};
    for (DWORD user = 0; user < XUSER_MAX_COUNT; user++)
        if (XInputGetState(user, &s) == ERROR_SUCCESS) {
            fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: controller %lu is connected\n", user);
            return 0;
        }
    DWORD get = XInputGetState(0, &s);
    DWORD set = XInputSetState(0, &v);
    printf("imported: %lu %lu\n", get, set);
    dll("xinput1_4.dll");
    dll("xinput1_3.dll");
    dll("xinput9_1_0.dll");
    poll_metric();
    return 0;
}
