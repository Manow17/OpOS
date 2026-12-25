// The judge of the programs of win/tests/d3d. Every program includes it, by
// itself or through nine.h, ten.h, eleven.h or twelve.h, before it makes
// anything. ARCHITECTURE.md, "What tests it (Phase 9)".
//
// * With Microsoft's DLLs nothing gets the PC's graphics card: each function
//   that makes a device is replaced here by one that looks first, and ends
//   the program when it is asked for anything but WARP, the reference device
//   or the one that draws nothing. Our own DLLs never touch the card.
// * `say` prints a line, `result` a call's HRESULT; all runs must print the
//   same. `picture` saves one, `need` ends the program when a call fails.
//
// The first lines of a program say what `cargo xtask d3d` has to know:
//
//   // shader: NAME PROFILE        entry point NAME of PROGRAM.hlsl, compiled
//                                  by the SDK, as `const BYTE NAME[]` in
//                                  <shaders.h>
//   // waits: 114, 115             may end with "not supported" until these
//                                  pieces are merged
//   // check: NAME                 it is this joined check of gpu/waits.rs
//   // windows only: WHY           runs with Microsoft's DLLs alone
#pragma once

#include <windows.h>
#include <d3d9.h>
#include <d3d10_1.h>
#include <d3d11_4.h>
#include <d3d12.h>
#include <dxgi1_6.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>

namespace judge {

// How a program ends; xtask/src/d3d/compare.rs knows them too.
enum : UINT { FAILED_CALL = 1, STOPPED = 76, UNSUPPORTED = 77 };

[[noreturn]] inline void end(UINT code, const char *how, ...) {
    va_list args;
    va_start(args, how);
    fprintf(stderr, "judge: ");
    vfprintf(stderr, how, args);
    fprintf(stderr, "\n");
    va_end(args);
    fflush(nullptr);
    // At once: other threads may be about to draw.
    TerminateProcess(GetCurrentProcess(), code);
    abort();
}

// Whether our DLLs answer: the names programs know lead into opd3d.dll.
inline bool ours() { return GetModuleHandleW(L"opd3d.dll") != nullptr; }

// ---- What a program prints ----------------------------------------------

inline void say(const char *how, ...) {
    va_list args;
    va_start(args, how);
    vprintf(how, args);
    va_end(args);
    putchar('\n');
    fflush(stdout);
}

inline HRESULT result(const char *what, HRESULT code) {
    say("%s: %08lx", what, (unsigned long)code);
    return code;
}

// For the calls a program cannot go on without.
inline void need(const char *what, HRESULT code) {
    if (SUCCEEDED(code)) return;
    if (ours() && (code == E_NOTIMPL || code == DXGI_ERROR_UNSUPPORTED || code == D3DERR_NOTAVAILABLE))
        end(UNSUPPORTED, "not supported: %s: %08lx", what, (unsigned long)code);
    end(FAILED_CALL, "%s failed: %08lx", what, (unsigned long)code);
}

// The program's path without `.exe`.
inline const char *path() {
    static char text[MAX_PATH];
    if (!*text) {
        GetModuleFileNameA(nullptr, text, MAX_PATH);
        if (char *dot = strrchr(text, '.')) *dot = 0;
    }
    return text;
}

// Keeps a picture of at most 256x256, red first, 8 bits a channel, as
// PROGRAM.NAME.picture. `steps`: how far a channel may be off; more than 1
// needs a reason beside the call.
inline void picture(const char *name, UINT width, UINT height, const void *rgba, size_t pitch, int steps = 1) {
    char file[MAX_PATH + 64];
    sprintf_s(file, "%s.%s.picture", path(), name);
    FILE *f = nullptr;
    if (width > 256 || height > 256 || fopen_s(&f, file, "wb")) end(FAILED_CALL, "no picture %s", name);
    fprintf(f, "%u %u %d\n", width, height, steps);
    for (UINT y = 0; y < height; y++) fwrite((const char *)rgba + y * pitch, 4, width, f);
    fclose(f);
}

// A window that is never shown.
inline HWND window(int width, int height) {
    HWND made = CreateWindowExW(0, L"STATIC", L"judge", WS_POPUP, 0, 0, width, height, nullptr, nullptr, GetModuleHandleW(nullptr), nullptr);
    if (!made) end(FAILED_CALL, "no window: %lu", GetLastError());
    return made;
}

// ---- Who may draw ---------------------------------------------------------

[[noreturn]] inline void stop(const char *what, const char *why) { end(STOPPED, "stopped: %s %s", what, why); }

// WARP is "Microsoft Basic Render Driver", 1414:008c.
inline void only_warp(const char *what, IUnknown *adapter) {
    if (ours()) return;
    IDXGIAdapter *a = nullptr;
    DXGI_ADAPTER_DESC about = {};
    if (!adapter || FAILED(adapter->QueryInterface(&a)) || FAILED(a->GetDesc(&about)) || about.VendorId != 0x1414 || about.DeviceId != 0x8c)
        stop(what, "asks for an adapter that is not WARP");
    a->Release();
}

// Before a device of Direct3D 10 or 11 is made. (10's driver types have the
// same numbers.)
inline void before(const char *what, IDXGIAdapter *adapter, int driver) {
    if (ours()) return;
    if (adapter) return only_warp(what, adapter);
    if (driver != D3D_DRIVER_TYPE_WARP && driver != D3D_DRIVER_TYPE_REFERENCE && driver != D3D_DRIVER_TYPE_NULL)
        stop(what, "asks for the graphics card");
}

// And after: what was asked for WARP must be WARP.
inline HRESULT after(const char *what, int driver, HRESULT code, IUnknown *device) {
    if (ours() || FAILED(code) || !device || driver == D3D_DRIVER_TYPE_REFERENCE || driver == D3D_DRIVER_TYPE_NULL) return code;
    IDXGIDevice *dxgi = nullptr;
    IDXGIAdapter *adapter = nullptr;
    if (FAILED(device->QueryInterface(&dxgi)) || FAILED(dxgi->GetAdapter(&adapter))) stop(what, "does not say whose device it is");
    only_warp(what, adapter);
    adapter->Release(), dxgi->Release();
    return code;
}

inline HRESULT WINAPI create11(IDXGIAdapter *adapter, D3D_DRIVER_TYPE driver, HMODULE software, UINT flags, const D3D_FEATURE_LEVEL *levels, UINT count, UINT sdk, ID3D11Device **device, D3D_FEATURE_LEVEL *level, ID3D11DeviceContext **context) {
    before("D3D11CreateDevice", adapter, driver);
    HRESULT code = D3D11CreateDevice(adapter, driver, software, flags, levels, count, sdk, device, level, context);
    return after("D3D11CreateDevice", driver, code, device ? *device : nullptr);
}

inline HRESULT WINAPI create11(IDXGIAdapter *adapter, D3D_DRIVER_TYPE driver, HMODULE software, UINT flags, const D3D_FEATURE_LEVEL *levels, UINT count, UINT sdk, const DXGI_SWAP_CHAIN_DESC *desc, IDXGISwapChain **chain, ID3D11Device **device, D3D_FEATURE_LEVEL *level, ID3D11DeviceContext **context) {
    before("D3D11CreateDeviceAndSwapChain", adapter, driver);
    HRESULT code = D3D11CreateDeviceAndSwapChain(adapter, driver, software, flags, levels, count, sdk, desc, chain, device, level, context);
    return after("D3D11CreateDeviceAndSwapChain", driver, code, device ? *device : nullptr);
}

inline HRESULT WINAPI create10(IDXGIAdapter *adapter, D3D10_DRIVER_TYPE driver, HMODULE software, UINT flags, UINT sdk, ID3D10Device **device) {
    before("D3D10CreateDevice", adapter, driver);
    HRESULT code = D3D10CreateDevice(adapter, driver, software, flags, sdk, device);
    return after("D3D10CreateDevice", driver, code, device ? *device : nullptr);
}

inline HRESULT WINAPI create10(IDXGIAdapter *adapter, D3D10_DRIVER_TYPE driver, HMODULE software, UINT flags, UINT sdk, DXGI_SWAP_CHAIN_DESC *desc, IDXGISwapChain **chain, ID3D10Device **device) {
    before("D3D10CreateDeviceAndSwapChain", adapter, driver);
    HRESULT code = D3D10CreateDeviceAndSwapChain(adapter, driver, software, flags, sdk, desc, chain, device);
    return after("D3D10CreateDeviceAndSwapChain", driver, code, device ? *device : nullptr);
}

inline HRESULT WINAPI create10_1(IDXGIAdapter *adapter, D3D10_DRIVER_TYPE driver, HMODULE software, UINT flags, D3D10_FEATURE_LEVEL1 level, UINT sdk, ID3D10Device1 **device) {
    before("D3D10CreateDevice1", adapter, driver);
    HRESULT code = D3D10CreateDevice1(adapter, driver, software, flags, level, sdk, device);
    return after("D3D10CreateDevice1", driver, code, device ? *device : nullptr);
}

inline HRESULT WINAPI create10_1(IDXGIAdapter *adapter, D3D10_DRIVER_TYPE driver, HMODULE software, UINT flags, D3D10_FEATURE_LEVEL1 level, UINT sdk, DXGI_SWAP_CHAIN_DESC *desc, IDXGISwapChain **chain, ID3D10Device1 **device) {
    before("D3D10CreateDeviceAndSwapChain1", adapter, driver);
    HRESULT code = D3D10CreateDeviceAndSwapChain1(adapter, driver, software, flags, level, sdk, desc, chain, device);
    return after("D3D10CreateDeviceAndSwapChain1", driver, code, device ? *device : nullptr);
}

// Without an adapter Direct3D 12 takes the first one: the card.
inline HRESULT WINAPI create12(IUnknown *adapter, D3D_FEATURE_LEVEL level, REFIID iid, void **device) {
    only_warp("D3D12CreateDevice", adapter);
    return D3D12CreateDevice(adapter, level, iid, device);
}

// Direct3D 9 makes its devices in a method: the object gets a table of its
// own in which those two look first.
struct Nine {
    enum { CREATE_DEVICE = 16, CREATE_DEVICE_EX = 20, METHODS = 22 };
    using Create = HRESULT(WINAPI *)(IDirect3D9 *, UINT, D3DDEVTYPE, HWND, DWORD, D3DPRESENT_PARAMETERS *, IDirect3DDevice9 **);
    using CreateEx = HRESULT(WINAPI *)(IDirect3D9Ex *, UINT, D3DDEVTYPE, HWND, DWORD, D3DPRESENT_PARAMETERS *, D3DDISPLAYMODEEX *, IDirect3DDevice9Ex **);
    static void **theirs(bool ex) { static void *table[2]; return &table[ex]; }

    static void only_reference(D3DDEVTYPE type) {
        if (type != D3DDEVTYPE_REF && type != D3DDEVTYPE_NULLREF) stop("CreateDevice", "asks for the graphics card");
    }
    template <bool EX> static HRESULT WINAPI create(IDirect3D9 *self, UINT adapter, D3DDEVTYPE type, HWND focus, DWORD flags, D3DPRESENT_PARAMETERS *how, IDirect3DDevice9 **device) {
        only_reference(type);
        return ((Create)((void **)*theirs(EX))[CREATE_DEVICE])(self, adapter, type, focus, flags, how, device);
    }
    static HRESULT WINAPI create_ex(IDirect3D9Ex *self, UINT adapter, D3DDEVTYPE type, HWND focus, DWORD flags, D3DPRESENT_PARAMETERS *how, D3DDISPLAYMODEEX *mode, IDirect3DDevice9Ex **device) {
        only_reference(type);
        return ((CreateEx)((void **)*theirs(true))[CREATE_DEVICE_EX])(self, adapter, type, focus, flags, how, mode, device);
    }
    template <bool EX> static void watch(IUnknown *made) {
        static void *table[METHODS];
        if (!made || ours()) return;
        void ***object = (void ***)made;
        if (*object == table) return;
        *theirs(EX) = *object;
        memcpy(table, *object, sizeof(void *) * (EX ? METHODS : CREATE_DEVICE + 1));
        table[CREATE_DEVICE] = (void *)create<EX>;
        if (EX) table[CREATE_DEVICE_EX] = (void *)create_ex;
        *object = table;
    }
};

inline IDirect3D9 *WINAPI create9(UINT sdk) {
    IDirect3D9 *made = Direct3DCreate9(sdk);
    Nine::watch<false>(made);
    return made;
}

inline HRESULT WINAPI create9(UINT sdk, IDirect3D9Ex **made) {
    HRESULT code = Direct3DCreate9Ex(sdk, made);
    if (SUCCEEDED(code) && made) Nine::watch<true>(*made);
    return code;
}

// By name nobody would look.
inline FARPROC WINAPI address(HMODULE module, LPCSTR name) {
    static const char *const MAKERS[] = {"D3D10CreateDevice", "D3D10CoreCreateDevice", "D3D11CreateDevice", "D3D11CoreCreateDevice", "D3D12CreateDevice", "D3D12GetInterface", "Direct3DCreate9"};
    if (!ours() && (ULONG_PTR)name > 0xffff)
        for (const char *maker : MAKERS)
            if (!strncmp(name, maker, strlen(maker))) stop("GetProcAddress", "asks for a function that makes devices");
    return GetProcAddress(module, name);
}

// ---- Whose DLLs these are, for the harness ----------------------------------

struct Whose {
    Whose() {
        wchar_t dll[MAX_PATH] = L"", exe[MAX_PATH] = L"";
        HMODULE own = GetModuleHandleW(L"opd3d.dll");
        GetModuleFileNameW(own, dll, MAX_PATH), GetModuleFileNameW(nullptr, exe, MAX_PATH);
        if (wchar_t *end = wcsrchr(dll, L'\\')) *end = 0;
        if (wchar_t *end = wcsrchr(exe, L'\\')) *end = 0;
        fprintf(stderr, "judge: %s\n", !own ? "Microsoft's DLLs" : _wcsicmp(dll, exe) ? "our DLLs, the system's" : "our DLLs, beside the program");
        fflush(stderr);
    }
};
inline Whose whose;

} // namespace judge

#define D3D11CreateDevice judge::create11
#define D3D11CreateDeviceAndSwapChain judge::create11
#define D3D10CreateDevice judge::create10
#define D3D10CreateDeviceAndSwapChain judge::create10
#define D3D10CreateDevice1 judge::create10_1
#define D3D10CreateDeviceAndSwapChain1 judge::create10_1
#define D3D12CreateDevice judge::create12
#define Direct3DCreate9 judge::create9
#define Direct3DCreate9Ex judge::create9
#define GetProcAddress judge::address
// It may quietly take the card's device instead of the one it is given.
#define Direct3DCreate9On12 judge_does_not_allow_Direct3DCreate9On12
#define Direct3DCreate9On12Ex judge_does_not_allow_Direct3DCreate9On12Ex

using judge::need;
using judge::result;
using judge::say;
