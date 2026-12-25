/* Lists of devices: made, looked through to the end, thrown away; devices
 * and classes that are not there. */
// libs: setupapi
#include <windows.h>
#include <setupapi.h>
#include <stdio.h>
#include <string.h>

/* A class of interfaces that no device has. */
static const GUID NOBODY = {0x12345678, 1, 2, {3, 4, 5, 6, 7, 8, 9, 10}};
#define WRONG ((HDEVINFO)(size_t)0x1234)
#define NONE INVALID_HANDLE_VALUE

/* What a call gave, and its error beside it. */
#define TELL(what, call)                            \
    do {                                            \
        int answer;                                 \
        DWORD error;                                \
        SetLastError(1234);                         \
        answer = (call);                            \
        error = GetLastError();                     \
        printf("%s: %d %lx\n", what, answer, error); \
    } while (0)

static void made(void)
{
    HDEVINFO set;
    GUID class_of;

    TELL("no class", SetupDiGetClassDevsW(NULL, NULL, NULL, 0) == NONE);
    TELL("no class, present", SetupDiGetClassDevsA(NULL, NULL, NULL, DIGCF_PRESENT) == NONE);
    TELL("interfaces of an enumerator", SetupDiGetClassDevsW(&NOBODY, L"NOPE", NULL, DIGCF_DEVICEINTERFACE) == NONE);
    TELL("into a wrong list", SetupDiGetClassDevsExW(&NOBODY, NULL, NULL, DIGCF_DEVICEINTERFACE, WRONG, NULL, NULL) == NONE);
    set = SetupDiCreateDeviceInfoList(NULL, NULL);
    TELL("into another", SetupDiGetClassDevsExW(&NOBODY, NULL, NULL, DIGCF_DEVICEINTERFACE, set, NULL, NULL) == set);
    TELL("its class", SetupDiGetDeviceInfoListClass(set, &class_of));
    TELL("gone", SetupDiDestroyDeviceInfoList(set));
    TELL("gone again", SetupDiDestroyDeviceInfoList(set));
    TELL("never there", SetupDiDestroyDeviceInfoList(NULL));
    set = SetupDiCreateDeviceInfoList(&NOBODY, NULL);
    TELL("with a class", SetupDiGetDeviceInfoListClass(set, &class_of));
    printf("the same %d\n", IsEqualGUID(&class_of, &NOBODY));
    SetupDiDestroyDeviceInfoList(set);
}

static void looked_through(void)
{
    HDEVINFO set = SetupDiGetClassDevsA(&NOBODY, NULL, NULL, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
    SP_DEVINFO_DATA device;
    SP_DEVICE_INTERFACE_DATA interface_data;
    SP_DEVINSTALL_PARAMS_A params;
    DWORD needed = 7, kind;
    char text[200];

    memset(&device, 0, sizeof device);
    memset(&interface_data, 0, sizeof interface_data);
    memset(&params, 0x55, sizeof params);
    device.cbSize = sizeof device;
    interface_data.cbSize = sizeof interface_data;
    params.cbSize = sizeof params;
    printf("made %d\n", set != NONE);
    TELL("first device", SetupDiEnumDeviceInfo(set, 0, &device));
    TELL("sixth device", SetupDiEnumDeviceInfo(set, 5, &device));
    TELL("of a wrong list", SetupDiEnumDeviceInfo(WRONG, 0, &device));
    TELL("of none", SetupDiEnumDeviceInfo(NONE, 0, &device));
    TELL("first interface", SetupDiEnumDeviceInterfaces(set, NULL, &NOBODY, 0, &interface_data));
    TELL("of a wrong device", SetupDiEnumDeviceInterfaces(set, &device, &NOBODY, 0, &interface_data));
    TELL("of a wrong list", SetupDiEnumDeviceInterfaces(WRONG, NULL, &NOBODY, 0, &interface_data));
    TELL("its path", SetupDiGetDeviceInterfaceDetailW(set, &interface_data, NULL, 0, &needed, NULL));
    TELL("its key", SetupDiOpenDevRegKey(set, &device, DICS_FLAG_GLOBAL, 0, DIREG_DEV, KEY_READ) == (HKEY)NONE);
    TELL("a wrong list's key", SetupDiOpenDevRegKey(WRONG, &device, DICS_FLAG_GLOBAL, 0, DIREG_DEV, KEY_READ) == (HKEY)NONE);
    TELL("its name", SetupDiGetDeviceRegistryPropertyA(set, &device, SPDRP_DEVICEDESC, &kind, (BYTE *)text, sizeof text, &needed));
    TELL("its identifier", SetupDiGetDeviceInstanceIdA(set, &device, text, sizeof text, &needed));
    printf("needed still %lu\n", needed);
    TELL("a device by name", SetupDiOpenDeviceInfoW(set, L"USB\\VID_1&PID_2\\3", NULL, 0, &device));
    TELL("no name", SetupDiOpenDeviceInfoW(set, L"nope", NULL, 0, NULL));
    TELL("an interface by name", SetupDiOpenDeviceInterfaceW(set, L"\\\\?\\usb#vid_1#3#{12345678-0001-0002-0304-05060708090a}", 0, &interface_data));
    TELL("without a name", SetupDiOpenDeviceInterfaceW(set, NULL, 0, &interface_data));
    TELL("how to install", SetupDiGetDeviceInstallParamsA(set, NULL, &params));
    printf("flags %lx %lx, path %d\n", params.Flags, params.FlagsEx, params.DriverPath[0]);
    params.cbSize = 4;
    TELL("wrong structure", SetupDiGetDeviceInstallParamsA(set, NULL, &params));
    TELL("gone", SetupDiDestroyDeviceInfoList(set));
}

static void classes(void)
{
    GUID found;
    DWORD count = 7;
    char name[100];

    TELL("no such class", SetupDiClassGuidsFromNameA("NoSuchClass", &found, 1, &count));
    printf("found %lu\n", count);
    TELL("no name", SetupDiClassGuidsFromNameW(NULL, &found, 1, &count));
    TELL("name of a class", SetupDiClassNameFromGuidA(&NOBODY, name, sizeof name, NULL));
    TELL("description", SetupDiGetClassDescriptionA(&NOBODY, name, sizeof name, NULL));
    TELL("key", SetupDiOpenClassRegKey(&NOBODY, KEY_READ) == (HKEY)NONE);
    TELL("interface's key", SetupDiOpenClassRegKeyExA(&NOBODY, KEY_READ, DIOCR_INTERFACE, NULL, NULL) == (HKEY)NONE);
}

int main(void)
{
    made();
    looked_through();
    classes();
    return 0;
}
