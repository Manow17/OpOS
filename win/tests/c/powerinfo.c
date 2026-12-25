/* powrprof: the sizes and errors of CallNtPowerInformation, the clocks'
   shape, and what the scheme functions refuse. */
// libs: powrprof
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <powrprof.h>

/* PROCESSOR_POWER_INFORMATION, which no header has. */
typedef struct {
    ULONG number, most, current, limit, deepest, idle;
} Processor;

static unsigned long ask(int level, void *to, ULONG size)
{
    return (unsigned long)CallNtPowerInformation((POWER_INFORMATION_LEVEL)level, NULL, 0, to, size);
}

static void sizes(const char *what, int level, ULONG size)
{
    static BYTE p[8192];
    unsigned long exact = ask(level, p, size), less = ask(level, p, size - 1), more = ask(level, p, sizeof p);
    unsigned long none = ask(level, NULL, 0), input = (unsigned long)CallNtPowerInformation((POWER_INFORMATION_LEVEL)level, p, 4, p, sizeof p);
    printf("%s: exact %08lx, one less %08lx, more %08lx, none %08lx, with input %08lx\n", what, exact, less, more, none, input);
}

static void clocks(void)
{
    static Processor p[256];
    SYSTEM_INFO info;
    DWORD i, good = 0;
    GetSystemInfo(&info);
    sizes("processors", ProcessorInformation, info.dwNumberOfProcessors * sizeof(Processor));
    ask(ProcessorInformation, p, sizeof p);
    for (i = 0; i < info.dwNumberOfProcessors; i++)
        good += p[i].number == i && p[i].most > 200 && p[i].most < 10000 && p[i].current > 0 && p[i].limit <= p[i].most;
    printf("all of them sensible: %d\n", good == info.dwNumberOfProcessors);
}

typedef DWORD(WINAPI *Read)(HKEY, const GUID *, const GUID *, const GUID *, ULONG *, BYTE *, DWORD *);
typedef DWORD(WINAPI *Register)(const GUID *, DWORD, HANDLE, HANDLE *);
typedef DWORD(WINAPI *Forget)(HANDLE);
typedef HRESULT(WINAPI *Modes)(ULONG, void *, void *, void **);
typedef HRESULT(WINAPI *Leave)(void *);

int main(void)
{
    HMODULE dll = GetModuleHandleA("powrprof.dll");
    SYSTEM_POWER_CAPABILITIES c;
    GUID g = {1, 2, 3, {4}};
    BYTE value[16];
    DWORD size = 16;
    HANDLE h;
    void *p;
    BOOLEAN ok;
    sizes("capabilities", SystemPowerCapabilities, sizeof c);
    sizes("battery", SystemBatteryState, sizeof(SYSTEM_BATTERY_STATE));
    clocks();
    printf("no such level: %08lx\n", ask(77, &c, sizeof c));
    memset(&c, 0x77, sizeof c);
    ok = GetPwrCapabilities(&c);
    printf("capabilities: %d, a button %d, off %d\n", ok, c.PowerButtonPresent, c.SystemS5);
    printf("a value of no scheme: %lu\n", ((Read)(void *)GetProcAddress(dll, "PowerReadACValue"))(NULL, NULL, &g, &g, NULL, value, &size));
    printf("nobody to tell: %lu %lu\n", ((Register)(void *)GetProcAddress(dll, "PowerSettingRegisterNotification"))(&g, 2, NULL, &h),
           ((Register)(void *)GetProcAddress(dll, "PowerSettingRegisterNotification"))(NULL, 2, NULL, &h));
    printf("forget nobody: %lu\n", ((Forget)(void *)GetProcAddress(dll, "PowerSettingUnregisterNotification"))(NULL));
    printf("and of sleep: %lu\n", ((Forget)(void *)GetProcAddress(dll, "PowerUnregisterSuspendResumeNotification"))(NULL));
    printf("modes: %08lx\n", (unsigned long)((Modes)(void *)GetProcAddress(dll, "PowerRegisterForEffectivePowerModeNotifications"))(1, NULL, NULL, &p));
    printf("leave them: %08lx\n", (unsigned long)((Leave)(void *)GetProcAddress(dll, "PowerUnregisterFromEffectivePowerModeNotifications"))(NULL));
    return 0;
}
