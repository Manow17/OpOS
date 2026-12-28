// A thousand chains made, sized and dropped leave nothing behind.
// waits: 113, 115
#include "chains.h"
#include <psapi.h>
#pragma comment(lib, "psapi.lib")

static SIZE_T bytes() {
    PROCESS_MEMORY_COUNTERS_EX now = {};
    GetProcessMemoryInfo(GetCurrentProcess(), (PROCESS_MEMORY_COUNTERS *)&now, sizeof now);
    return now.PrivateUsage;
}

static DWORD handles() {
    DWORD now = 0;
    GetProcessHandleCount(GetCurrentProcess(), &now);
    return now;
}

int main() {
    Device device;
    HWND window = judge::window(64, 64);
    const UINT WAITABLE = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
    HRESULT worst = S_OK;
    auto round = [&](int n) {
        const auto kind = KINDS[n % 4];
        const UINT flags = n % 8 == 7 ? WAITABLE : 0;
        auto S = chain(device, window, desc(kind, 2, flags));
        auto one = buffer(S);
        device.clear(one, n % 256);
        drop(one);
        auto keep = [&](HRESULT code) { worst = FAILED(code) ? code : worst; };
        keep(S->Present(0, 0));
        keep(S->ResizeBuffers(3, 40, 20, DXGI_FORMAT_UNKNOWN, flags));
        keep(S->Present(0, 0));
        one = buffer(S);
        keep(one ? S_OK : E_FAIL);
        drop(one);
        if (S->Release()) worst = E_UNEXPECTED;
        device.settle();
    };
    for (int n = 0; n < 200; n++) round(n);
    const SIZE_T memory = bytes();
    const DWORD open = handles(), counted = refs(device.device);
    for (int n = 0; n < 1000; n++) round(n);
    result("the worst answer", worst);
    const LONG_PTR more = (LONG_PTR)(bytes() - memory) / 1024, others = (LONG)(handles() - open);
    fprintf(stderr, "%lld KiB, %lld handles more\n", (long long)more, (long long)others);
    // A chain of 40x20 alone is 9 KiB and four handles.
    say("less than 2 MiB more: %d, less than 20 handles: %d", more < 2048, others < 20);
    say("the device is held as before: %d", refs(device.device) == counted);
}
