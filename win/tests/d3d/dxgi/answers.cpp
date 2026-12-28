// A chain's smaller methods, asked rightly and wrongly.
// waits: 113, 115
#include "chains.h"

static HWND window;

#define ASK(call) result(#call, S->call)
#define FACE(object, what, method, Interface)                              \
    {                                                                      \
        IUnknown *face = (IUnknown *)1;                                    \
        result(what " as " #Interface, (object)->method(__uuidof(Interface), (void **)&face)); \
        say("  a pointer: %d", face != nullptr);                           \
        drop(face);                                                        \
    }

static void nothing_to_write(IDXGISwapChain4 *S) {
    say("-- nowhere to write");
    ASK(GetDesc(nullptr));
    ASK(GetDesc1(nullptr));
    ASK(GetFullscreenDesc(nullptr));
    ASK(GetHwnd(nullptr));
    ASK(GetLastPresentCount(nullptr));
    ASK(GetFrameStatistics(nullptr));
    ASK(GetFullscreenState(nullptr, nullptr));
    ASK(GetContainingOutput(nullptr));
    ASK(GetMaximumFrameLatency(nullptr));
    ASK(GetCoreWindow(__uuidof(IUnknown), nullptr));
    ASK(GetRestrictToOutput(nullptr));
    ASK(GetRotation(nullptr));
    ASK(GetSourceSize(nullptr, nullptr));
    ASK(CheckColorSpaceSupport(DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, nullptr));
    ASK(GetBuffer(0, __uuidof(IUnknown), nullptr));
    ASK(SetBackgroundColor(nullptr));
    ASK(ResizeTarget(nullptr));
}

static void relations(Device &device, IDXGISwapChain4 *S) {
    say("-- who is whose");
    FACE(S, "parent", GetParent, IDXGIFactory);
    FACE(S, "parent", GetParent, IDXGIAdapter);
    FACE(S, "parent", GetParent, IUnknown);
    FACE(S, "device", GetDevice, IDXGIDevice);
    FACE(S, "device", GetDevice, IUnknown);
    FACE(S, "device", GetDevice, ID3D12Device);
    IUnknown *own = nullptr, *back = nullptr;
    device.device->QueryInterface(&own);
    S->GetDevice(IID_PPV_ARGS(&back));
    say("the device itself: %d", own == back);
    drop(own), drop(back);
    IUnknown *nowhere = (IUnknown *)1;
    ASK(GetCoreWindow(IID_PPV_ARGS(&nowhere)));
    say("  a pointer: %d", nowhere != nullptr);
    IDXGIOutput *output = (IDXGIOutput *)1;
    ASK(GetRestrictToOutput(&output));
    say("  a pointer: %d", output != nullptr);
    output = nullptr;
    ASK(GetContainingOutput(&output));
    HWND told = nullptr;
    ASK(GetHwnd(&told));
    say("  this window: %d", told == window);
    BOOL full = TRUE;
    output = (IDXGIOutput *)1;
    ASK(GetFullscreenState(&full, &output));
    say("  full %d, a pointer: %d", full, output != nullptr);
    ASK(SetFullscreenState(FALSE, nullptr));
    DXGI_FRAME_STATISTICS statistics;
    ASK(GetFrameStatistics(&statistics));
}

static void settings(IDXGISwapChain4 *S) {
    say("-- what can be set");
    DXGI_RGBA color = {.5f, .25f, 1, 1}, back = {};
    ASK(SetBackgroundColor(&color));
    ASK(GetBackgroundColor(&back));
    say("  %g %g %g %g", back.r, back.g, back.b, back.a);
    color.r = 2;
    ASK(SetBackgroundColor(&color));
    DXGI_MODE_ROTATION rotation = (DXGI_MODE_ROTATION)9;
    HRESULT code = S->GetRotation(&rotation);
    say("rotation: %08lx %u", (unsigned long)code, rotation);
    for (UINT r = 0; r < 6; r++) say("rotation %u: %08lx", r, (unsigned long)S->SetRotation((DXGI_MODE_ROTATION)r));
    S->SetRotation(DXGI_MODE_ROTATION_IDENTITY);
    UINT width = 0, height = 0;
    auto size = [&] {
        HRESULT code = S->GetSourceSize(&width, &height);
        say("  source %08lx %u %u", (unsigned long)code, width, height);
    };
    size();
    ASK(SetSourceSize(20, 10));
    size();
    ASK(SetSourceSize(33, 10));
    ASK(SetSourceSize(0, 10));
    ASK(SetSourceSize(32, 16));
    DXGI_MATRIX_3X2_F matrix = {1, 0, 0, 1, 0, 0};
    ASK(SetMatrixTransform(&matrix));
    ASK(GetMatrixTransform(&matrix));
    // (WARP shows HDR10's space too; the screen of OpOS is sRGB.)
    for (UINT space : {0, 1, 25, 99}) {
        UINT how = 9;
        HRESULT code = S->CheckColorSpaceSupport((DXGI_COLOR_SPACE_TYPE)space, &how);
        say("colours %u: %08lx %u, set %08lx", space, (unsigned long)code, how, (unsigned long)S->SetColorSpace1((DXGI_COLOR_SPACE_TYPE)space));
    }
    S->SetColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
    char data[64] = {};
    for (UINT kind : {0, 1, 2, 9})
        for (UINT bytes : {0, 28, 4}) say("light %u of %u bytes: %08lx", kind, bytes, (unsigned long)S->SetHDRMetaData((DXGI_HDR_METADATA_TYPE)kind, bytes, data));
    UINT most = 77;
    code = S->GetMaximumFrameLatency(&most);
    say("latency: %08lx %u", (unsigned long)code, most);
    ASK(SetMaximumFrameLatency(2));
    HANDLE wait = S->GetFrameLatencyWaitableObject();
    say("waitable: %d; mono: %d", wait != nullptr, S->IsTemporaryMonoSupported());
    if (wait) CloseHandle(wait);
}

int main() {
    Device device;
    window = judge::window(64, 64);
    for (auto kind : KINDS) {
        say("==== %s", name(kind));
        auto S = chain(device, window, desc(kind, flips(kind) ? 3 : 1));
        nothing_to_write(S), relations(device, S), settings(S);
        say("left: %lu", S->Release());
        device.settle();
    }
    say("==== buffers");
#define BUFFER(at, Interface)                                                            \
    {                                                                                    \
        IUnknown *face = (IUnknown *)1;                                                  \
        result("buffer " #at " as " #Interface, S->GetBuffer(at, __uuidof(Interface), (void **)&face)); \
        say("  a pointer: %d", face != nullptr);                                         \
        drop(face);                                                                      \
    }
    auto S = chain(device, window, desc(DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, 3));
    BUFFER(0, IUnknown);
    BUFFER(0, ID3D11Resource);
    BUFFER(0, ID3D11Texture2D);
    BUFFER(0, ID3D11Texture2D1);
    BUFFER(0, IDXGISurface);
    BUFFER(0, IDXGISurface2);
    BUFFER(0, IDXGIResource1);
    BUFFER(0, IDXGIKeyedMutex);
    BUFFER(0, ID3D11Buffer);
    BUFFER(2, ID3D11Texture2D);
    BUFFER(3, ID3D11Texture2D);
    auto one = buffer(S), two = buffer(S), last = buffer(S, 2);
    say("the same twice: %d, the last another: %d", one == two, one != last);
    drop(two), drop(last), drop(one);
    say("left: %lu", S->Release());

    say("==== a window that is gone");
    for (auto kind : {DXGI_SWAP_EFFECT_DISCARD, DXGI_SWAP_EFFECT_FLIP_DISCARD}) {
        device.settle();
        window = judge::window(64, 64);
        S = chain(device, window, desc(kind, 2));
        ASK(Present(0, 0));
        DestroyWindow(window);
        ASK(Present(0, 0));
        ASK(Present(1, 0));
        ASK(Present(0, DXGI_PRESENT_TEST));
        ASK(ResizeBuffers(0, 0, 0, DXGI_FORMAT_UNKNOWN, 0));
        ASK(ResizeBuffers(0, 8, 8, DXGI_FORMAT_UNKNOWN, 0));
        DXGI_MODE_DESC mode = {64, 64};
        ASK(ResizeTarget(&mode));
        HWND told = (HWND)1;
        ASK(GetHwnd(&told));
        say("  a window: %d", told != nullptr);
        drop(S);
    }
}
