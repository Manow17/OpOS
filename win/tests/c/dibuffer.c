/* DirectInput's buffered data while nothing happens: GetDeviceData's
   errors and their order, with and without a buffer, acquired or not, and
   what it does to the count; SetEventNotification; Poll; and the calls for
   force feedback and output on devices that have neither. */
// libs: dinput8 user32
#include "helpers/dinp.h"

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))
#define ITEM sizeof(DIDEVICEOBJECTDATA)

static void get(IDirectInputDevice8A *d, const char *what, DWORD size, int array, DWORD n, DWORD flags)
{
    DIDEVICEOBJECTDATA data[8];
    HRESULT hr = IDirectInputDevice8_GetDeviceData(d, size, array ? data : NULL, &n, flags);
    printf("  %s: %08lx, count %lx\n", what, (unsigned long)hr, (unsigned long)n);
}

static void data(IDirectInputDevice8A *d)
{
    DWORD before = dp_input();
    puts("-- GetDeviceData");
    get(d, "no buffer, not acquired", ITEM, 1, 8, 0);
    get(d, "no buffer, wrong size", 7, 1, 8, 0);
    HR("a buffer of 8", dp_buffer(d, 8));
    get(d, "not acquired", ITEM, 1, 8, 0);
    get(d, "not acquired, wrong size", 7, 1, 8, 0);
    HR("Acquire", IDirectInputDevice8_Acquire(d));
    get(d, "acquired", ITEM, 1, 8, 0);
    get(d, "peek", ITEM, 1, 8, DIGDD_PEEK);
    get(d, "count 0", ITEM, 1, 0, 0);
    get(d, "null, all", ITEM, 0, INFINITE, 0);
    get(d, "null, 3", ITEM, 0, 3, 0);
    get(d, "null, peek", ITEM, 0, INFINITE, DIGDD_PEEK);
    get(d, "size 0", 0, 1, 8, 0);
    get(d, "size 0, null", 0, 0, INFINITE, 0);
    get(d, "size 16", 16, 1, 8, 0);
    get(d, "size 20", 20, 1, 8, 0);
    get(d, "size 28", 28, 1, 8, 0);
    get(d, "flags 80000000", ITEM, 1, 8, 0x80000000);
    HR("Unacquire", IDirectInputDevice8_Unacquire(d));
    HR("no buffer", dp_buffer(d, 0));
    HR("Acquire", IDirectInputDevice8_Acquire(d));
    get(d, "acquired, no buffer", ITEM, 1, 8, 0);
    get(d, "null, all", ITEM, 0, INFINITE, 0);
    get(d, "wrong size", 7, 1, 8, 0);
    dp_check_rest(before);
}

static void events(IDirectInputDevice8A *d)
{
    HANDLE e = CreateEventA(NULL, FALSE, FALSE, NULL), other = CreateEventA(NULL, TRUE, FALSE, NULL), mutex = CreateMutexA(NULL, FALSE, NULL);
    DWORD before = dp_input();
    puts("-- SetEventNotification");
    HR("acquired", IDirectInputDevice8_SetEventNotification(d, e));
    HR("acquired, null", IDirectInputDevice8_SetEventNotification(d, NULL));
    HR("Unacquire", IDirectInputDevice8_Unacquire(d));
    HR("null, none set", IDirectInputDevice8_SetEventNotification(d, NULL));
    HR("an event", IDirectInputDevice8_SetEventNotification(d, e));
    HR("the same", IDirectInputDevice8_SetEventNotification(d, e));
    HR("another", IDirectInputDevice8_SetEventNotification(d, other));
    HR("null", IDirectInputDevice8_SetEventNotification(d, NULL));
    HR("another", IDirectInputDevice8_SetEventNotification(d, other));
    HR("null", IDirectInputDevice8_SetEventNotification(d, NULL));
    HR("no handle", IDirectInputDevice8_SetEventNotification(d, (HANDLE)0x12344));
    HR("INVALID_HANDLE_VALUE", IDirectInputDevice8_SetEventNotification(d, INVALID_HANDLE_VALUE));
    HR("a mutex", IDirectInputDevice8_SetEventNotification(d, mutex));
    HR("an event", IDirectInputDevice8_SetEventNotification(d, e));
    DWORD set = WaitForSingleObject(e, 0);
    HR("Acquire", IDirectInputDevice8_Acquire(d));
    DWORD acquired = WaitForSingleObject(e, 0);
    HR("Unacquire", IDirectInputDevice8_Unacquire(d));
    DWORD unacquired = WaitForSingleObject(e, 0);
    printf("signalled: %d %d %d\n", set == WAIT_OBJECT_0, acquired == WAIT_OBJECT_0, unacquired == WAIT_OBJECT_0);
    HR("null", IDirectInputDevice8_SetEventNotification(d, NULL));
    CloseHandle(e);
    CloseHandle(other);
    CloseHandle(mutex);
    dp_check_rest(before);
}

static BOOL CALLBACK no_effect(LPCDIEFFECTINFOA i, void *p)
{
    (void)i;
    (void)p;
    puts("called");
    return DIENUM_STOP;
}

static BOOL CALLBACK no_created(LPDIRECTINPUTEFFECT e, void *p)
{
    (void)e;
    (void)p;
    puts("called");
    return DIENUM_STOP;
}

static BOOL CALLBACK no_file_effect(LPCDIFILEEFFECT e, void *p)
{
    (void)e;
    (void)p;
    puts("called");
    return DIENUM_STOP;
}

static void effects(IDirectInputDevice8A *d)
{
    static const DWORD commands[] = {DISFFC_RESET, DISFFC_STOPALL, DISFFC_PAUSE, DISFFC_CONTINUE, DISFFC_SETACTUATORSON, DISFFC_SETACTUATORSOFF, 0, 3, 0x40};
    DWORD st = 0xAAAA, n = 1;
    IDirectInputEffect *e = (IDirectInputEffect *)1;
    DIEFFECTINFOA info = {sizeof info};
    DIEFFESCAPE escape = {sizeof escape};
    DIDEVICEOBJECTDATA item = {0};
    HR("Poll", IDirectInputDevice8_Poll(d));
    HR("GetForceFeedbackState", IDirectInputDevice8_GetForceFeedbackState(d, &st));
    printf(" %lx\n", (unsigned long)st);
    HR("GetForceFeedbackState, null", IDirectInputDevice8_GetForceFeedbackState(d, NULL));
    for (int i = 0; i < COUNT(commands); i++) {
        HRESULT hr = IDirectInputDevice8_SendForceFeedbackCommand(d, commands[i]);
        printf("SendForceFeedbackCommand %lx: %08lx\n", (unsigned long)commands[i], (unsigned long)hr);
    }
    HR("CreateEffect", IDirectInputDevice8_CreateEffect(d, &GUID_ConstantForce, NULL, &e, NULL));
    printf(" %s\n", e ? "not null" : "null");
    HR("CreateEffect, null out", IDirectInputDevice8_CreateEffect(d, &GUID_ConstantForce, NULL, NULL, NULL));
    HR("EnumEffects", IDirectInputDevice8_EnumEffects(d, no_effect, NULL, DIEFT_ALL));
    HR("EnumEffects, null", IDirectInputDevice8_EnumEffects(d, NULL, NULL, DIEFT_ALL));
    HR("GetEffectInfo", IDirectInputDevice8_GetEffectInfo(d, &info, &GUID_ConstantForce));
    HR("GetEffectInfo, null", IDirectInputDevice8_GetEffectInfo(d, NULL, &GUID_ConstantForce));
    info.dwSize = 3;
    HR("GetEffectInfo, size 3", IDirectInputDevice8_GetEffectInfo(d, &info, &GUID_ConstantForce));
    HR("EnumCreatedEffectObjects", IDirectInputDevice8_EnumCreatedEffectObjects(d, no_created, NULL, 0));
    HR("EnumCreatedEffectObjects, null", IDirectInputDevice8_EnumCreatedEffectObjects(d, NULL, NULL, 0));
    HR("EnumCreatedEffectObjects, flags", IDirectInputDevice8_EnumCreatedEffectObjects(d, no_created, NULL, 1));
    HR("Escape", IDirectInputDevice8_Escape(d, &escape));
    HR("Escape, null", IDirectInputDevice8_Escape(d, NULL));
    escape.dwSize = 3;
    HR("Escape, size 3", IDirectInputDevice8_Escape(d, &escape));
    HR("SendDeviceData", IDirectInputDevice8_SendDeviceData(d, sizeof item, &item, &n, 0));
    printf(" %lu\n", (unsigned long)n);
    HR("SendDeviceData, flags", IDirectInputDevice8_SendDeviceData(d, sizeof item, &item, &n, 0x80));
    HR("EnumEffectsInFile, null", IDirectInputDevice8_EnumEffectsInFile(d, NULL, no_file_effect, NULL, 0));
    HR("EnumEffectsInFile, no file", IDirectInputDevice8_EnumEffectsInFile(d, "nofile.ffe", no_file_effect, NULL, 0));
    HR("EnumEffectsInFile, null callback", IDirectInputDevice8_EnumEffectsInFile(d, "nofile.ffe", NULL, NULL, 0));
    HR("WriteEffectToFile, null", IDirectInputDevice8_WriteEffectToFile(d, NULL, 0, NULL, 0));
    HR("RunControlPanel, flags", IDirectInputDevice8_RunControlPanel(d, NULL, 1));
    HR("RunControlPanel, no window", IDirectInputDevice8_RunControlPanel(d, (HWND)0x12345678, 0));
    HR("BuildActionMap, null", IDirectInputDevice8_BuildActionMap(d, NULL, NULL, 0));
    HR("SetActionMap, null", IDirectInputDevice8_SetActionMap(d, NULL, NULL, 0));
    HR("GetImageInfo, null", IDirectInputDevice8_GetImageInfo(d, NULL));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    IDirectInput8A *di = dp_a();
    for (int k = 0; k < 2; k++) {
        const GUID *g = k ? &GUID_SysKeyboard : &GUID_SysMouse;
        printf("== %s\n", dp_guid(g));
        IDirectInputDevice8A *d = dp_dev(di, g);
        IDirectInputDevice8_SetDataFormat(d, k ? &c_dfDIKeyboard : &c_dfDIMouse2);
        data(d);
        events(d);
        puts("-- the rest, not acquired");
        effects(d);
        puts("-- the rest, acquired");
        IDirectInputDevice8_Acquire(d);
        effects(d);
        IDirectInputDevice8_Release(d);
    }
    IDirectInput8_Release(di);
    return 0;
}
