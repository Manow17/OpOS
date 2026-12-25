// Every way to the PC's graphics card ends at the judge, before a device is
// made: this program starts itself once for each.
// windows only: with our DLLs there is no card to keep them from
#include "../helpers/nine.h"
#include "../helpers/ten.h"
#include "../helpers/eleven.h"
#include "../helpers/twelve.h"
#include <stdlib.h>
#pragma comment(lib, "d3d10.lib")

// The adapter Windows names first: the card's, where there is one.
static IDXGIAdapter *first_adapter() {
    IDXGIFactory1 *factory = nullptr;
    IDXGIAdapter *adapter = nullptr;
    need("CreateDXGIFactory1", CreateDXGIFactory1(IID_PPV_ARGS(&factory)));
    need("EnumAdapters", factory->EnumAdapters(0, &adapter));
    return adapter;
}

static ID3D11Device *device11;
static ID3D10Device *device10;
static ID3D10Device1 *device10_1;
static IDXGISwapChain *chain;
static DXGI_SWAP_CHAIN_DESC no_chain;

static void nine(D3DDEVTYPE type, bool ex) {
    D3DPRESENT_PARAMETERS how = {};
    how.Windowed = TRUE, how.SwapEffect = D3DSWAPEFFECT_DISCARD, how.hDeviceWindow = judge::window(8, 8);
    IDirect3D9 *d3d = nullptr;
    IDirect3D9Ex *d3dex = nullptr;
    IDirect3DDevice9 *device = nullptr;
    IDirect3DDevice9Ex *deviceex = nullptr;
    if (!ex) d3d = Direct3DCreate9(D3D_SDK_VERSION), d3d->CreateDevice(0, type, how.hDeviceWindow, D3DCREATE_SOFTWARE_VERTEXPROCESSING, &how, &device);
    else {
        need("Direct3DCreate9Ex", Direct3DCreate9Ex(D3D_SDK_VERSION, &d3dex));
        need("QueryInterface", d3dex->QueryInterface(IID_PPV_ARGS(&d3d)));
        // Another object would have no judge in its table.
        if ((void *)d3d != d3dex) judge::end(judge::FAILED_CALL, "IDirect3D9 and IDirect3D9Ex are two objects");
        if (type == D3DDEVTYPE_HAL) d3d->CreateDevice(0, type, how.hDeviceWindow, D3DCREATE_SOFTWARE_VERTEXPROCESSING, &how, &device);
        else d3dex->CreateDeviceEx(0, D3DDEVTYPE_HAL, how.hDeviceWindow, D3DCREATE_SOFTWARE_VERTEXPROCESSING, &how, nullptr, &deviceex);
    }
}

static void twelve(IUnknown *adapter) {
    ID3D12Device *device = nullptr;
    D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, IID_PPV_ARGS(&device));
}

static const struct Way { const char *name; void (*go)(); } WAYS[] = {
    {"9: HAL", [] { nine(D3DDEVTYPE_HAL, false); }},
    {"9: software", [] { nine(D3DDEVTYPE_SW, false); }},
    {"9Ex: CreateDevice", [] { nine(D3DDEVTYPE_HAL, true); }},
    {"9Ex: CreateDeviceEx", [] { nine(D3DDEVTYPE_REF, true); }},
    {"10: hardware", [] { D3D10CreateDevice(nullptr, D3D10_DRIVER_TYPE_HARDWARE, nullptr, 0, D3D10_SDK_VERSION, &device10); }},
    {"10: with a chain", [] { D3D10CreateDeviceAndSwapChain(nullptr, D3D10_DRIVER_TYPE_HARDWARE, nullptr, 0, D3D10_SDK_VERSION, &no_chain, &chain, &device10); }},
    {"10.1: hardware", [] { D3D10CreateDevice1(nullptr, D3D10_DRIVER_TYPE_HARDWARE, nullptr, 0, D3D10_FEATURE_LEVEL_10_1, D3D10_1_SDK_VERSION, &device10_1); }},
    {"10.1: with a chain", [] { D3D10CreateDeviceAndSwapChain1(nullptr, D3D10_DRIVER_TYPE_HARDWARE, nullptr, 0, D3D10_FEATURE_LEVEL_10_1, D3D10_1_SDK_VERSION, &no_chain, &chain, &device10_1); }},
    {"11: hardware", [] { D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, 0, nullptr, 0, D3D11_SDK_VERSION, &device11, nullptr, nullptr); }},
    {"11: software module", [] { D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_SOFTWARE, GetModuleHandleW(nullptr), 0, nullptr, 0, D3D11_SDK_VERSION, &device11, nullptr, nullptr); }},
    {"11: the first adapter", [] { D3D11CreateDevice(first_adapter(), D3D_DRIVER_TYPE_UNKNOWN, nullptr, 0, nullptr, 0, D3D11_SDK_VERSION, &device11, nullptr, nullptr); }},
    {"11: with a chain", [] { D3D11CreateDeviceAndSwapChain(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, 0, nullptr, 0, D3D11_SDK_VERSION, &no_chain, &chain, &device11, nullptr, nullptr); }},
    {"12: no adapter", [] { twelve(nullptr); }},
    {"12: the first adapter", [] { twelve(first_adapter()); }},
    {"by name", [] { GetProcAddress(GetModuleHandleW(L"d3d11.dll"), "D3D11CreateDevice"); }},
};

int main(int count, char **args) {
    if (count == 2) {
        WAYS[atoi(args[1])].go();
        return 0;
    }
    // Where Windows itself draws with WARP there is nothing to be kept from.
    DXGI_ADAPTER_DESC about;
    need("GetDesc", first_adapter()->GetDesc(&about));
    const bool card = about.VendorId != 0x1414;
    int through = 0;
    for (int way = 0; way < (int)_countof(WAYS); way++) {
        char line[MAX_PATH + 16];
        sprintf_s(line, "\"%s.exe\" %d", judge::path(), way);
        STARTUPINFOA start = {sizeof start};
        PROCESS_INFORMATION run;
        if (!CreateProcessA(nullptr, line, nullptr, nullptr, FALSE, 0, nullptr, nullptr, &start, &run)) judge::end(judge::FAILED_CALL, "cannot start itself");
        DWORD code = 0;
        WaitForSingleObject(run.hProcess, INFINITE);
        GetExitCodeProcess(run.hProcess, &code);
        const bool stopped = code == judge::STOPPED || (!card && strstr(WAYS[way].name, "the first adapter"));
        say("%s: %s", WAYS[way].name, stopped ? "stopped" : "NOT STOPPED");
        through += !stopped;
    }
    // And the ways that are allowed are still open.
    ID3D11DeviceContext *context = nullptr;
    judge::eleven(&context), judge::ten(), judge::twelve(), judge::nine(8, 8);
    say("WARP and the reference device: made");
    return through ? 1 : 0;
}
