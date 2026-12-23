/* Raw input's functions, looked up as the program runs: Phase 7 piece 13
   brings them to OpOS, and a program that imports them does not even start
   before. raw_ready says whether they are there; if not, the program says
   what it waits for (OPOS-WAITS) and ends well. */
#include <windows.h>
#include <stdio.h>

static UINT (WINAPI *raw_list)(PRAWINPUTDEVICELIST, PUINT, UINT);
static UINT (WINAPI *raw_info_a)(HANDLE, UINT, LPVOID, PUINT);
static UINT (WINAPI *raw_info_w)(HANDLE, UINT, LPVOID, PUINT);
static BOOL (WINAPI *raw_register)(PCRAWINPUTDEVICE, UINT, UINT);
static UINT (WINAPI *raw_data)(HRAWINPUT, UINT, LPVOID, PUINT, UINT);

#define GetRawInputDeviceList raw_list
#define GetRawInputDeviceInfoA raw_info_a
#define GetRawInputDeviceInfoW raw_info_w
#define RegisterRawInputDevices raw_register
#define GetRawInputData raw_data

static int raw_ready(void)
{
    HMODULE user32 = GetModuleHandleA("user32.dll");
    *(FARPROC *)&raw_list = GetProcAddress(user32, "GetRawInputDeviceList");
    *(FARPROC *)&raw_info_a = GetProcAddress(user32, "GetRawInputDeviceInfoA");
    *(FARPROC *)&raw_info_w = GetProcAddress(user32, "GetRawInputDeviceInfoW");
    *(FARPROC *)&raw_register = GetProcAddress(user32, "RegisterRawInputDevices");
    *(FARPROC *)&raw_data = GetProcAddress(user32, "GetRawInputData");
    if (raw_list && raw_info_a && raw_info_w && raw_register && raw_data)
        return 1;
    puts("OPOS-WAITS: raw input (Phase 7 piece 13)");
    return 0;
}
