/* The tree of devices: its root, what the root has not, devices that are
 * not there, empty lists, the errors behind the return codes. */
// libs: cfgmgr32
#include <windows.h>
#include <initguid.h>
#include <devpropdef.h>
#include <cfgmgr32.h>
#include <stdio.h>
#include <string.h>

typedef DWORD(WINAPI *MapError)(CONFIGRET, DWORD);

static const GUID NOBODY = {0x12345678, 1, 2, {3, 4, 5, 6, 7, 8, 9, 10}};
#define NOBODYS_TEXT L"{12345678-0001-0002-0304-05060708090A}"
#define WRONG ((DEVINST)0x7ffffff0)

static void show(const char *what, CONFIGRET r)
{
    printf("%s: %lx\n", what, r);
}

static void root(void)
{
    DEVINST node = 7, other = 7;
    ULONG size = 7, state = 0, problem = 7;
    WCHAR id[100];
    char narrow[100];
    HKEY key;

    show("the root", CM_Locate_DevNodeW(&node, NULL, CM_LOCATE_DEVNODE_NORMAL));
    show("by name", CM_Locate_DevNodeA(&other, (DEVINSTID_A) "htree\\root\\0", CM_LOCATE_DEVNODE_NORMAL));
    printf("the same %d\n", node == other);
    show("identifier", CM_Get_Device_IDW(node, id, 100, 0));
    printf("%ls\n", id);
    show("in bytes", CM_Get_Device_IDA(node, narrow, 100, 0));
    printf("%s\n", narrow);
    show("without room for a NUL", CM_Get_Device_IDW(node, id, 12, 0));
    show("too short", CM_Get_Device_IDW(node, id, 4, 0));
    printf("%.4ls\n", id);
    show("size", CM_Get_Device_ID_Size(&size, node, 0));
    printf("%lu\n", size);
    show("state", CM_Get_DevNode_Status(&state, &problem, node, 0));
    printf("runs %d, problem %lu\n", (state & DN_STARTED) != 0, problem);
    show("parent", CM_Get_Parent(&other, node, 0));
    show("sibling", CM_Get_Sibling(&other, node, 0));
    show("depth", CM_Get_Depth(&size, node, 0));
    printf("%lu\n", size);
    show("key", CM_Open_DevNode_Key(node, KEY_READ, 0, RegDisposition_OpenExisting, &key, 0));
    size = sizeof id;
    show("property 0", CM_Get_DevNode_Registry_PropertyW(node, 0, NULL, id, &size, 0));
    show("without a size", CM_Get_DevNode_Registry_PropertyW(node, CM_DRP_CLASS, NULL, id, NULL, 0));
}

static void missing(void)
{
    static const WCHAR *const IDS[] = {L"USB\\VID_1&PID_2\\3", L"nope", L"a\\b", L"a\\b\\c\\d"};
    DEVINST node = 7;
    ULONG size = 7, problem;
    WCHAR id[100];
    HKEY key;
    int i;

    for (i = 0; i < 4; i++) {
        CONFIGRET r = CM_Locate_DevNodeW(&node, (DEVINSTID_W)IDS[i], CM_LOCATE_DEVNODE_NORMAL);
        printf("%ls: %lx %lu\n", IDS[i], r, node);
    }
    show("nowhere to write", CM_Locate_DevNodeW(NULL, NULL, 0));
    show("unknown flags", CM_Locate_DevNodeW(&node, NULL, 0x100));
    show("identifier", CM_Get_Device_IDW(WRONG, id, 100, 0));
    show("size", CM_Get_Device_ID_Size(&size, WRONG, 0));
    printf("%lu\n", size);
    show("state", CM_Get_DevNode_Status(&size, &problem, WRONG, 0));
    show("child", CM_Get_Child(&node, WRONG, 0));
    show("child for nobody", CM_Get_Child(NULL, WRONG, 0));
    show("key", CM_Open_DevNode_Key(WRONG, KEY_READ, 0, RegDisposition_OpenExisting, &key, 0));
    size = sizeof id;
    show("property", CM_Get_DevNode_Registry_PropertyW(WRONG, CM_DRP_CLASS, NULL, id, &size, 0));
}

static void lists(void)
{
    static WCHAR all[1 << 18];
    WCHAR little[2] = {7, 7}, *id;
    ULONG size = 7;
    int roots = 0;

    show("by enumerator", CM_Get_Device_ID_List_SizeW(&size, L"NOPE", CM_GETIDLIST_FILTER_ENUMERATOR));
    printf("%lu\n", size);
    show("listed", CM_Get_Device_ID_ListW(L"NOPE", little, 2, CM_GETIDLIST_FILTER_ENUMERATOR));
    printf("%d\n", little[0]);
    show("by class", CM_Get_Device_ID_List_SizeW(&size, NOBODYS_TEXT, CM_GETIDLIST_FILTER_CLASS));
    printf("%lu\n", size);
    show("no class", CM_Get_Device_ID_List_SizeW(&size, L"xx", CM_GETIDLIST_FILTER_CLASS));
    show("by service", CM_Get_Device_ID_List_SizeA(&size, "NoSuchService", CM_GETIDLIST_FILTER_SERVICE));
    printf("%lu\n", size);
    show("without a filter", CM_Get_Device_ID_ListW(NULL, little, 2, CM_GETIDLIST_FILTER_ENUMERATOR));
    show("too short", CM_Get_Device_ID_ListW(NULL, little, 2, CM_GETIDLIST_FILTER_NONE));
    show("no room", CM_Get_Device_ID_ListW(NULL, little, 0, CM_GETIDLIST_FILTER_NONE));
    show("unknown flags", CM_Get_Device_ID_List_SizeW(&size, NULL, 0x4000000));
    show("all", CM_Get_Device_ID_ListW(NULL, all, 1 << 18, CM_GETIDLIST_FILTER_NONE));
    for (id = all; *id != 0; id += wcslen(id) + 1) {
        roots += _wcsicmp(id, L"HTREE\\ROOT\\0") == 0;
    }
    printf("the root %d times\n", roots);
    show("interfaces", CM_Get_Device_Interface_List_SizeW(&size, (LPGUID)&NOBODY, NULL, CM_GET_DEVICE_INTERFACE_LIST_PRESENT));
    printf("%lu\n", size);
    little[0] = 7;
    show("listed", CM_Get_Device_Interface_ListW((LPGUID)&NOBODY, NULL, little, 2, CM_GET_DEVICE_INTERFACE_LIST_PRESENT));
    printf("%d\n", little[0]);
    show("no room", CM_Get_Device_Interface_ListW((LPGUID)&NOBODY, NULL, little, 0, CM_GET_DEVICE_INTERFACE_LIST_PRESENT));
}

/* CM_NOTIFY_FILTER and what goes with it, newer than MinGW's headers. */
typedef struct {
    DWORD size, flags, kind, reserved;
    union {
        GUID class_guid;
        HANDLE handle;
        WCHAR id[200];
    } what;
} Filter;
typedef DWORD(CALLBACK *Told)(void *, void *, int, void *, DWORD);
typedef CONFIGRET(WINAPI *Register)(Filter *, void *, Told, void **);
typedef CONFIGRET(WINAPI *Unregister)(void *);

static DWORD CALLBACK told(void *h, void *context, int action, void *data, DWORD size)
{
    return ERROR_SUCCESS;
}

static void notifications(void)
{
    static const char *const NAMES[] = {"a class", "a class and all", "all classes", "no handle", "nobody", "somebody", "all devices", "a ninth kind"};
    static const int KINDS[] = {0, 0, 0, 1, 2, 2, 2, 9}, FLAGS[] = {0, 1, 1, 0, 0, 0, 2, 0};
    HMODULE m = GetModuleHandleA("cfgmgr32");
    Register keep = (Register)(void *)GetProcAddress(m, "CM_Register_Notification");
    Unregister back = (Unregister)(void *)GetProcAddress(m, "CM_Unregister_Notification");
    Filter filter;
    void *h;
    CONFIGRET r;
    int i;

    for (i = 0; i < 8; i++) {
        memset(&filter, 0, sizeof filter);
        filter.size = sizeof filter;
        filter.kind = KINDS[i];
        filter.flags = FLAGS[i];
        if (i < 2)
            filter.what.class_guid = NOBODY;
        if (i == 4)
            wcscpy(filter.what.id, L"USB\\VID_1&PID_2\\3");
        if (i == 5)
            wcscpy(filter.what.id, L"HTREE\\ROOT\\0");
        h = (void *)7;
        r = keep(&filter, NULL, told, &h);
        printf("notified of %s: %lx, %d\n", NAMES[i], r, h != NULL);
        if (h != NULL)
            show("given back", back(h));
    }
    show("without a filter", keep(NULL, NULL, told, &h));
    show("without a callback", keep(&filter, NULL, NULL, &h));
    show("without a handle", keep(&filter, NULL, told, NULL));
    filter.size = 8;
    filter.kind = 0;
    show("too small", keep(&filter, NULL, told, &h));
    show("nothing given back", back(NULL));
}

/* Only of a device that is not there. */
static void changes(void)
{
    static const DEVPROPKEY KEY = {{1, 2, 3, {4}}, 5};
    static const WCHAR *const PATHS[] = {L"\\\\?\\nope", L"", L"\\\\?\\a#b#c#" NOBODYS_TEXT, NULL};
    PNP_VETO_TYPE veto = 9;
    WCHAR name[100];
    BYTE value = 1;
    HKEY key;
    int i;

    if (CM_Get_Device_IDW(WRONG, name, 100, 0) == CR_SUCCESS)
        return;
    for (i = 0; i < 4; i++)
        show("interface's key", CM_Open_Device_Interface_KeyW(PATHS[i], KEY_READ, RegDisposition_OpenExisting, &key, 0));
    show("nowhere to write", CM_Open_Device_Interface_KeyW(PATHS[0], KEY_READ, RegDisposition_OpenExisting, NULL, 0));
    show("unknown flags", CM_Open_Device_Interface_KeyW(PATHS[0], KEY_READ, RegDisposition_OpenExisting, &key, 8));
    show("set a property", CM_Set_DevNode_PropertyW(WRONG, &KEY, DEVPROP_TYPE_BYTE, &value, 1, 0));
    show("without a key", CM_Set_DevNode_PropertyW(WRONG, NULL, DEVPROP_TYPE_BYTE, &value, 1, 0));
    show("without a value", CM_Set_DevNode_PropertyW(WRONG, &KEY, DEVPROP_TYPE_BYTE, NULL, 1, 0));
    show("unknown flags", CM_Set_DevNode_PropertyW(WRONG, &KEY, DEVPROP_TYPE_BYTE, &value, 1, 0x100));
    show("set up", CM_Setup_DevNode(WRONG, CM_SETUP_DEVNODE_READY));
    show("unknown flags", CM_Setup_DevNode(WRONG, 0x1000));
    show("uninstall", CM_Uninstall_DevNode(WRONG, 0));
    show("unknown flags", CM_Uninstall_DevNode(WRONG, 0x1000));
    show("remove", CM_Query_And_Remove_SubTreeW(WRONG, &veto, name, 100, CM_REMOVE_UI_NOT_OK));
    printf("veto %d\n", veto);
    show("unknown flags", CM_Query_And_Remove_SubTreeW(WRONG, NULL, NULL, 0, 0x1000 | CM_REMOVE_UI_NOT_OK));
}

int main(void)
{
    /* Newer than MinGW's headers. */
    MapError map = (MapError)(void *)GetProcAddress(GetModuleHandleA("cfgmgr32"), "CM_MapCrToWin32Err");
    int i;

    root();
    missing();
    lists();
    notifications();
    changes();
    printf("errors:");
    for (i = 0; i < NUM_CR_RESULTS + 1; i++) {
        printf(" %lu", map(i, 9999));
    }
    printf("\nversion %x\n", CM_Get_Version());
    return 0;
}
