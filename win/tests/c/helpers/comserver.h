/* comserver.dll's classes and interfaces, for C and C++, and their entries in
   the registry: under HKEY_CURRENT_USER only, and only the classes below. A
   program calls server_remove_all before it begins and when it ends. Include
   it first, after COBJMACROS is defined. */
#ifndef COMSERVER_H
#define COMSERVER_H
#ifndef _CRT_SECURE_NO_WARNINGS
#define _CRT_SECURE_NO_WARNINGS
#endif
#include <windows.h>
#include <objbase.h>
#include <stdio.h>
#include <string.h>

/* What the server's classes do. The number is the last byte of the CLSID. */
enum server_class {
    PLAIN,      /* ICounter and ILabel, no aggregation */
    AGGREGATE,  /* the same, also inside another object */
    FREE,       /* aggregates the free-threaded marshaler, if ole32 has one */
    REFUSED,    /* DllGetClassObject: CLASS_E_CLASSNOTAVAILABLE */
    BROKEN,     /* DllGetClassObject: 0x80041234, and a pointer all the same */
    NOTHING,    /* DllGetClassObject: S_OK, but no pointer */
    UNMADE,     /* CreateInstance: 0x80045678 */
    UNGIVEN,    /* CreateInstance: S_OK, but no pointer */
    LONER,      /* its class object is no IClassFactory, only an ICounter */
    SPARE,      /* PLAIN again, for what is to be one DLL's second class */
    UNKNOWN_1,  /* never served by the DLL: for the program's own use */
    UNKNOWN_2,
    SERVER_CLASSES
};

/* {5C0F1E70-0B5D-4E0A-9A3C-4F704F530800} and up. The server takes any Data2,
   for a program that needs a class that was never used before. */
#define SERVER_CLSID(n) { 0x5C0F1E70, 0x0B5D, 0x4E0A, { 0x9A, 0x3C, 0x4F, 0x70, 0x4F, 0x53, 0x08, (n) } }
static const GUID CLSID_Plain = SERVER_CLSID(PLAIN);
static const GUID CLSID_Aggregate = SERVER_CLSID(AGGREGATE);
static const GUID CLSID_Free = SERVER_CLSID(FREE);
static const GUID CLSID_Refused = SERVER_CLSID(REFUSED);
static const GUID CLSID_Broken = SERVER_CLSID(BROKEN);
static const GUID CLSID_Nothing = SERVER_CLSID(NOTHING);
static const GUID CLSID_Unmade = SERVER_CLSID(UNMADE);
static const GUID CLSID_Ungiven = SERVER_CLSID(UNGIVEN);
static const GUID CLSID_Loner = SERVER_CLSID(LONER);
static const GUID CLSID_Spare = SERVER_CLSID(SPARE);
static const GUID CLSID_Unknown1 = SERVER_CLSID(UNKNOWN_1);
static const GUID CLSID_Unknown2 = SERVER_CLSID(UNKNOWN_2);

static const GUID IID_ICounter = { 0x5C0F1E71, 0x0B5D, 0x4E0A, { 0x9A, 0x3C, 0x4F, 0x70, 0x4F, 0x53, 0x08, 0x01 } };
static const GUID IID_ILabel = { 0x5C0F1E71, 0x0B5D, 0x4E0A, { 0x9A, 0x3C, 0x4F, 0x70, 0x4F, 0x53, 0x08, 0x02 } };
/* An interface that nobody has. */
static const GUID IID_INobody = { 0x5C0F1E71, 0x0B5D, 0x4E0A, { 0x9A, 0x3C, 0x4F, 0x70, 0x4F, 0x53, 0x08, 0x03 } };

#undef INTERFACE
#define INTERFACE ICounter
DECLARE_INTERFACE_(ICounter, IUnknown)
{
    BEGIN_INTERFACE
    STDMETHOD(QueryInterface)(THIS_ REFIID iid, void **out) PURE;
    STDMETHOD_(ULONG, AddRef)(THIS) PURE;
    STDMETHOD_(ULONG, Release)(THIS) PURE;
    /* 1, 2, 3 ... for each object. */
    STDMETHOD(Next)(THIS_ LONG *value) PURE;
    END_INTERFACE
};

#undef INTERFACE
#define INTERFACE ILabel
DECLARE_INTERFACE_(ILabel, IUnknown)
{
    BEGIN_INTERFACE
    STDMETHOD(QueryInterface)(THIS_ REFIID iid, void **out) PURE;
    STDMETHOD_(ULONG, AddRef)(THIS) PURE;
    STDMETHOD_(ULONG, Release)(THIS) PURE;
    /* The class's name. */
    STDMETHOD(Text)(THIS_ char *text, int size) PURE;
    END_INTERFACE
};
#undef INTERFACE

#if defined(COBJMACROS) && !defined(__cplusplus)
#define ICounter_QueryInterface(p, iid, out) (p)->lpVtbl->QueryInterface(p, iid, out)
#define ICounter_AddRef(p) (p)->lpVtbl->AddRef(p)
#define ICounter_Release(p) (p)->lpVtbl->Release(p)
#define ICounter_Next(p, value) (p)->lpVtbl->Next(p, value)
#define ILabel_QueryInterface(p, iid, out) (p)->lpVtbl->QueryInterface(p, iid, out)
#define ILabel_AddRef(p) (p)->lpVtbl->AddRef(p)
#define ILabel_Release(p) (p)->lpVtbl->Release(p)
#define ILabel_Text(p, text, size) (p)->lpVtbl->Text(p, text, size)
#endif

/* The DLL's other exports. */
typedef LONG (WINAPI *ServerCountFn)(void);     /* "ServerObjects": living objects; "ServerLocks" */
typedef void (WINAPI *ServerTraceFn)(int level); /* "ServerTrace": 0 silent, 1 (at first) calls, 2 also references */

/* Holds the DLL `file` beside the program (so that it says when it comes and
   goes only then) and sets what it says. */
static __inline void server_hold(const char *file, int level)
{
    HMODULE m = LoadLibraryA(file);
    ServerTraceFn f = (ServerTraceFn)(void *)GetProcAddress(m, "ServerTrace");
    if (f)
        f(level);
    else
        printf("%s is not there\n", file);
}

/* ----------------------------------------------------------- registry ---- */

static __inline void server_key(REFCLSID clsid, char *key, const char *below)
{
#ifdef __cplusplus
    const GUID *g = &clsid;
#else
    const GUID *g = clsid;
#endif
    sprintf(key, "Software\\Classes\\CLSID\\{%08lX-%04X-%04X-%02X%02X-%02X%02X%02X%02X%02X%02X}%s", (unsigned long)g->Data1, g->Data2, g->Data3,
            g->Data4[0], g->Data4[1], g->Data4[2], g->Data4[3], g->Data4[4], g->Data4[5], g->Data4[6], g->Data4[7], below);
}

/* A value of the class's key or of one below it ("\\InprocServer32"). */
static __inline void server_value(REFCLSID clsid, const char *below, const char *name, DWORD type, const char *text)
{
    char key[160];
    HKEY k;
    LONG e;
    server_key(clsid, key, below);
    e = RegCreateKeyExA(HKEY_CURRENT_USER, key, 0, NULL, 0, KEY_WRITE, NULL, &k, NULL);
    if (e == 0) {
        e = RegSetValueExA(k, name, 0, type, (const BYTE *)text, (DWORD)strlen(text) + 1);
        RegCloseKey(k);
    }
    if (e != 0)
        printf("the registry gave error %ld\n", e);
}

/* The full path of `file` beside the program. */
static __inline void server_path(char path[MAX_PATH], const char *file)
{
    GetModuleFileNameA(NULL, path, MAX_PATH);
    strcpy(strrchr(path, '\\') + 1, file);
}

/* Registers a class of the DLL `file` beside the program; `model` is its
   ThreadingModel, or NULL for none. */
static __inline void server_register(REFCLSID clsid, const char *file, const char *model)
{
    char path[MAX_PATH];
    server_path(path, file);
    server_value(clsid, "\\InprocServer32", NULL, REG_SZ, path);
    if (model)
        server_value(clsid, "\\InprocServer32", "ThreadingModel", REG_SZ, model);
}

static __inline void server_remove(REFCLSID clsid)
{
    char key[160];
    server_key(clsid, key, "");
    RegDeleteTreeA(HKEY_CURRENT_USER, key);
}

static __inline void server_remove_all(void)
{
    static HANDLE alone; /* the classes are one program's at a time, until it ends */
    GUID clsid = SERVER_CLSID(0);
    if (!alone) {
        alone = CreateMutexA(NULL, FALSE, "OpOS.TestClasses");
        WaitForSingleObject(alone, INFINITE);
    }
    for (; clsid.Data4[7] < SERVER_CLASSES; clsid.Data4[7]++)
#ifdef __cplusplus
        server_remove(clsid);
#else
        server_remove(&clsid);
#endif
}
#endif
