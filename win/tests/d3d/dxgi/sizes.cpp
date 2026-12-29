// ResizeBuffers and ResizeTarget: what they take, and what they leave.
// waits: 113, 115
#include "chains.h"

static HWND window;
static IDXGISwapChain4 *S;

static void now() {
    DXGI_SWAP_CHAIN_DESC1 d = {};
    S->GetDesc1(&d);
    UINT width = 0, height = 0;
    if (flips(d.SwapEffect)) S->GetSourceSize(&width, &height);
    say("  %ux%u format %u buffers %u flags %x, source %ux%u, counted %u", d.Width, d.Height, d.Format, d.BufferCount, d.Flags, width, height, count(S));
}

static void size(const char *what, UINT buffers, UINT width, UINT height, UINT format, UINT flags) {
    const HRESULT code = S->ResizeBuffers(buffers, width, height, (DXGI_FORMAT)format, flags);
    result(what, code);
    if (code == S_OK) now();
}

static void kind_of(Device &device, DXGI_SWAP_EFFECT kind, UINT made_with) {
    say("-- %s, made with %x", name(kind), made_with);
    S = chain(device, window, desc(kind, 2, made_with));
    need("Present", S->Present(0, 0));
    size("the same", 0, 32, 16, 0, made_with);
    size("the window's", 0, 0, 0, 0, made_with);
    size("no height", 0, 40, 0, 0, made_with);
    size("three buffers", 3, 20, 10, 0, made_with);
    size("one buffer", 1, 20, 10, 0, made_with);
    size("sixteen", 16, 20, 10, 0, made_with);
    size("seventeen", 17, 20, 10, 0, made_with);
    size("two again", 2, 20, 10, 0, made_with);
    for (UINT format : {87, 10, 24, 29, 91, 89, 61, 2, 28}) {
        char text[40];
        sprintf_s(text, "format %u", format);
        size(text, 0, 32, 16, format, made_with);
    }
    for (UINT flag : {0x1, 0x2, 0x4, 0x10, 0x20, 0x40, 0x80, 0x100, 0x800}) {
        char text[40];
        sprintf_s(text, "flag %x", flag);
        size(text, 0, 32, 16, 0, made_with ^ flag);
    }
    size("back", 0, 32, 16, 28, made_with);

    say("while a buffer is held");
    auto held = buffer(S);
    size("the same", 0, 32, 16, 0, made_with);
    size("another", 0, 20, 10, 0, made_with);
    size("seventeen", 17, 20, 10, 0, made_with);
    size("a wrong format", 0, 20, 10, 61, made_with);
    auto view = device.view(held);
    drop(held);
    size("only a view of it", 0, 20, 10, 0, made_with);
    drop(view), device.settle();
    size("none", 0, 20, 10, 0, made_with);
    held = buffer(S);
    device.bind(held);
    drop(held);
    size("bound and not held", 0, 24, 12, 0, made_with);
    held = buffer(S);
    device.clear(held, 50);
    need("Present", S->Present(0, 0));
    say("  it is drawn into: %u", device.read(buffer(S)));
    ID3D11Texture2D *again = buffer(S);
    again->Release(), again->Release(), held->Release();
    const UINT nodes[] = {1, 1};
    IUnknown *queues[] = {device.device, device.device};
    result("ResizeBuffers1", S->ResizeBuffers1(2, 20, 10, DXGI_FORMAT_UNKNOWN, made_with, nodes, queues));
    drop(S), device.settle();
}

static void target(Device &device) {
    say("-- ResizeTarget");
    S = chain(device, window, desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 2));
    auto client = [&](const char *what, UINT width, UINT height, UINT format = 28) {
        DXGI_MODE_DESC mode = {width, height, {60, 1}, (DXGI_FORMAT)format};
        const HRESULT code = S->ResizeTarget(&mode);
        RECT r, place;
        GetClientRect(window, &r), GetWindowRect(window, &place);
        say("%s: %08lx, client %ldx%ld at %ld,%ld, seen %d", what, (unsigned long)code, r.right, r.bottom, place.left, place.top, IsWindowVisible(window));
    };
    SetWindowPos(window, nullptr, 7, 9, 64, 64, SWP_NOZORDER | SWP_NOACTIVATE);
    client("larger", 90, 70), client("no width", 0, 40), client("a format there is not", 64, 64, 2);
    size("then the buffers", 0, 0, 0, 0, 0);
    drop(S), device.settle();
}

static void twelve() {
    say("-- Direct3D 12");
    Device queue(Device::QUEUE);
    S = chain(queue, window, desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 3));
    IUnknown *one = nullptr, *two = nullptr;
    need("GetBuffer", S->GetBuffer(0, IID_PPV_ARGS(&one)));
    need("GetBuffer", S->GetBuffer(1, IID_PPV_ARGS(&two)));
    size("two held", 0, 20, 10, 0, 0);
    drop(one);
    size("one held", 0, 20, 10, 0, 0);
    drop(two);
    need("Present", S->Present(0, 0));
    size("none", 0, 20, 10, 0, 0);
    say("index %u", S->GetCurrentBackBufferIndex());
    const UINT ones[] = {1, 1, 1}, zeros[] = {0, 0, 0};
    IUnknown *queues[] = {queue.device, queue.device, queue.device};
    result("with queues", S->ResizeBuffers1(3, 32, 16, DXGI_FORMAT_UNKNOWN, 0, ones, queues));
    result("for no node", S->ResizeBuffers1(3, 32, 16, DXGI_FORMAT_UNKNOWN, 0, zeros, queues));
    result("without nodes", S->ResizeBuffers1(3, 32, 16, DXGI_FORMAT_UNKNOWN, 0, nullptr, queues));
    result("without queues", S->ResizeBuffers1(3, 32, 16, DXGI_FORMAT_UNKNOWN, 0, ones, nullptr));
    now();
    drop(S);
}

int main() {
    Device device;
    window = judge::window(64, 64);
    for (auto kind : KINDS) kind_of(device, kind, 0);
    kind_of(device, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT);
    kind_of(device, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING);
    target(device), twelve();
}
