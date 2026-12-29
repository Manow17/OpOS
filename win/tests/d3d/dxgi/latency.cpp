// How many frames may be on their way: Present's wait, the device's number,
// and the object programs wait for.
// waits: 113, 115
#include "chains.h"

static HWND window;

// The device keeps the number, whatever chains it has.
static void number(Device &device) {
    say("-- the device's");
    IDXGIDevice1 *D = nullptr;
    UINT most = 0;
    need("IDXGIDevice1", device.device->QueryInterface(&D));
    result("GetMaximumFrameLatency", D->GetMaximumFrameLatency(&most));
    say("%u at first", most);
    for (UINT n : {0u, 1u, 16u, 17u}) {
        const HRESULT code = D->SetMaximumFrameLatency(n);
        D->GetMaximumFrameLatency(&most);
        say("%u: %08lx, then %u", n, (unsigned long)code, most);
    }
    D->SetMaximumFrameLatency(3);
    for (int n : {-8, -7, 7, 8}) say("priority %d: %08lx", n, (unsigned long)D->SetGPUThreadPriority(n));
    D->SetGPUThreadPriority(0);
    drop(D);
}

// How long thirty presents take, in milliseconds.
static double thirty(IDXGISwapChain4 *S, UINT interval, HRESULT &code) {
    LARGE_INTEGER frequency, from, to;
    QueryPerformanceFrequency(&frequency);
    QueryPerformanceCounter(&from);
    for (int i = 0; i < 30 && SUCCEEDED(code = S->Present(interval, 0)); i++) {}
    QueryPerformanceCounter(&to);
    return 1000.0 * (to.QuadPart - from.QuadPart) / frequency.QuadPart;
}

// Presents of an interval wait for the screen, others do not. Thirty frames
// take more than 90 ms, less those that may still be on their way: screens go
// from 60 to 240 times a second.
static void pace(Device &device, DXGI_SWAP_EFFECT kind) {
    auto S = chain(device, window, desc(kind, flips(kind) ? 4 : 1));
    HRESULT code = S_OK;
    UINT refused = 0;
    say("%s: without an interval it waited: %d, %08lx", name(kind), thirty(S, 0, code) > 90, (unsigned long)code);
    if (flips(kind)) {
        for (int i = 0; i < 12 && code == S_OK; i++) code = S->Present(2, DXGI_PRESENT_DO_NOT_WAIT);
        refused = code == DXGI_ERROR_WAS_STILL_DRAWING;
    }
    // With the older kinds Windows waits at every present, at every second one
    // or at none, as it likes, when nobody sees the window. Ours must wait, as
    // Microsoft documents.
    const bool waited = thirty(S, 1, code) > 90 || (!flips(kind) && !judge::ours());
    say("  refuses to wait %u, then %08lx, waited for the screen: %d", refused, (unsigned long)code, waited);
    drop(S), device.settle();
}

static UINT take(HANDLE wait, UINT most, DWORD ms) {
    UINT got = 0;
    while (got < most && WaitForSingleObject(wait, ms) == WAIT_OBJECT_0) got++;
    return got;
}

static void waitable(Device &device) {
    say("-- the object to wait for");
    auto S = chain(device, window, desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 3, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT));
    UINT most = 0;
    S->GetMaximumFrameLatency(&most);
    HANDLE wait = S->GetFrameLatencyWaitableObject(), other = S->GetFrameLatencyWaitableObject();
    say("latency %u, handles are others: %d", most, wait != other);
    CloseHandle(other);
    say("at first %u", take(wait, 1, 2000) + take(wait, 9, 200));
    UINT all = 0;
    for (int i = 0; i < 5; i++) {
        need("Present", S->Present(1, 0));
        all += take(wait, 1, 2000);
    }
    say("one for each present: %u, and no more: %u", all, take(wait, 9, 200));
    result("four", S->SetMaximumFrameLatency(4));
    say("so many more %u", take(wait, 3, 2000) + take(wait, 9, 200));
    result("two", S->SetMaximumFrameLatency(2));
    result("none", S->SetMaximumFrameLatency(0));
    S->GetMaximumFrameLatency(&most);
    say("now %u, more %u", most, take(wait, 9, 200));
    need("Present", S->Present(1, 0));
    result("another size", S->ResizeBuffers(0, 20, 10, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT));
    say("the one on its way %u", take(wait, 1, 2000) + take(wait, 9, 200));
    need("Present", S->Present(1, 0));
    say("then as before %u", take(wait, 1, 2000));
    drop(S);
    say("after the chain %u, the handle is good: %d", take(wait, 9, 50), CloseHandle(wait));
    device.settle();
}

int main() {
    Device device;
    window = judge::window(64, 64);
    number(device);
    say("-- Present's");
    for (auto kind : KINDS) pace(device, kind);
    waitable(device);
}
