/* Devices asked for in a way that fails on every PC: tbs without a context,
   avicap32 for a camera number nobody has. ReportFault is only looked up, for
   on Windows it would send a report. gameconfighelper finds nothing for a
   program without a package. */
#include <windows.h>
#include <stdio.h>

typedef UINT32(WINAPI *Info)(UINT32, void *);
typedef UINT32(WINAPI *Create)(const void *, void **);
typedef UINT32(WINAPI *Close)(void *);
typedef UINT32(WINAPI *Log)(UINT32, BYTE *, UINT32 *);
typedef HRESULT(WINAPI *Open)(const WCHAR *, void *, void *, void *);
typedef BOOL(WINAPI *Describe)(WORD, char *, int, char *, int);
typedef BOOL(WINAPI *DescribeW)(WORD, WCHAR *, int, WCHAR *, int);

static FARPROC function(const char *dll, const char *name)
{
    FARPROC f = GetProcAddress(LoadLibraryA(dll), name);
    if (!f) {
        printf("%s has no %s\n", dll, name);
        ExitProcess(1);
    }
    return f;
}

int main(void)
{
    Open open = (Open)(void *)function("gameconfighelper.dll", "OpenGameConfigForPackage");
    Info info = (Info)(void *)function("tbs.dll", "Tbsi_GetDeviceInfo");
    Create create = (Create)(void *)function("tbs.dll", "Tbsi_Context_Create");
    Close close = (Close)(void *)function("tbs.dll", "Tbsip_Context_Close");
    Log log = (Log)(void *)function("tbs.dll", "Tbsi_Get_TCG_Log_Ex");
    Describe narrow = (Describe)(void *)function("avicap32.dll", "capGetDriverDescriptionA");
    DescribeW wide = (DescribeW)(void *)function("avicap32.dll", "capGetDriverDescriptionW");
    UINT32 version = 2, a, b;
    void *context;
    char name[80], text[80];
    WCHAR wname[80], wtext[80];
    a = info(0, name);
    b = info(16, NULL);
    printf("info: %08x %08x\n", a, b);
    a = create(NULL, &context);
    b = create(&version, NULL);
    printf("create: %08x %08x\n", a, b);
    a = close(NULL);
    b = log(0, NULL, NULL);
    printf("close: %08x, log %08x\n", a, b);
    a = (UINT32)narrow(99, name, 80, text, 80);
    b = (UINT32)wide(99, wname, 80, wtext, 80);
    printf("camera 99: %u %u\n", a, b);
    printf("game configuration: %08lx\n", open(L"No.Such_1.0.0.0_x64__8wekyb3d8bbwe", NULL, NULL, NULL));
    function("tbs.dll", "Tbsip_Submit_Command");
    function("avicap32.dll", "capCreateCaptureWindowA");
    function("faultrep.dll", "ReportFault");
    return 0;
}
