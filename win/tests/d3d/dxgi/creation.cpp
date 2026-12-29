// Which swap chains there are, and how the others are refused.
// waits: 113, 115
#include "chains.h"

static Device *device;
static HWND window;

static void attempt(const char *what, const DXGI_SWAP_CHAIN_DESC1 &d, HWND where = window, IUnknown *with = device->device) {
    IDXGISwapChain1 *made = (IDXGISwapChain1 *)1;
    HRESULT code = factory()->CreateSwapChainForHwnd(with, where, &d, nullptr, nullptr, &made);
    say("%s: %08lx%s", what, (unsigned long)code, made == (IDXGISwapChain1 *)1 ? ", not touched" : made ? ", a chain" : "");
    if (made == (IDXGISwapChain1 *)1) return;
    drop(made);
    device->settle();
}

template <class Change> static void table(const char *what, const UINT *values, size_t count, Change change) {
    for (auto kind : KINDS)
        for (size_t i = 0; i < count; i++) {
            char text[80];
            auto d = desc(kind, flips(kind) ? 2 : 1);
            change(d, values[i]);
            sprintf_s(text, "%s, %s %x", name(kind), what, values[i]);
            attempt(text, d);
        }
}
#define TABLE(what, change, ...)                                                       \
    {                                                                                  \
        const UINT values[] = {__VA_ARGS__};                                           \
        table(what, values, std::size(values), [](DXGI_SWAP_CHAIN_DESC1 &d, UINT value) { change; }); \
    }

static void say_desc(IDXGISwapChain4 *chain) {
    DXGI_SWAP_CHAIN_DESC a = {};
    DXGI_SWAP_CHAIN_DESC1 b = {};
    DXGI_SWAP_CHAIN_FULLSCREEN_DESC c = {};
    chain->GetDesc(&a), chain->GetDesc1(&b), chain->GetFullscreenDesc(&c);
    say("  %ux%u %u/%u format %u order %u scaling %u samples %u usage %x buffers %u this window %d windowed %d kind %u flags %x", a.BufferDesc.Width, a.BufferDesc.Height, a.BufferDesc.RefreshRate.Numerator, a.BufferDesc.RefreshRate.Denominator,
        a.BufferDesc.Format, a.BufferDesc.ScanlineOrdering, a.BufferDesc.Scaling, a.SampleDesc.Count, a.BufferUsage, a.BufferCount, a.OutputWindow == window, a.Windowed, a.SwapEffect, a.Flags);
    say("  %ux%u format %u stereo %d samples %u usage %x buffers %u scaling %u kind %u alpha %u flags %x", b.Width, b.Height, b.Format, b.Stereo, b.SampleDesc.Count, b.BufferUsage, b.BufferCount, b.Scaling, b.SwapEffect, b.AlphaMode, b.Flags);
    say("  %u/%u order %u scaling %u windowed %d", c.RefreshRate.Numerator, c.RefreshRate.Denominator, c.ScanlineOrdering, c.Scaling, c.Windowed);
}

static void order() {
    say("-- what is looked at first");
    const auto KIND = DXGI_SWAP_EFFECT_FLIP_DISCARD;
    const HWND bad = (HWND)5;
    auto d = desc(KIND, 2);
    IDXGISwapChain1 *made = nullptr;
    result("no place", factory()->CreateSwapChainForHwnd(device->device, window, &d, nullptr, nullptr, nullptr));
    result("no description", factory()->CreateSwapChainForHwnd(device->device, window, nullptr, nullptr, nullptr, &made));
    attempt("no device", d, window, nullptr);
    attempt("no window", d, nullptr);
    attempt("a factory for a device", d, window, factory());
    attempt("a bad window", d, bad);
    attempt("the desktop", d, GetDesktopWindow());
    d.BufferCount = 1;
    attempt("one buffer and a bad window", d, bad);
    attempt("a bad format and a bad window", desc(KIND, 2, 0, DXGI_FORMAT_R32G32B32A32_FLOAT), bad);
    attempt("an older one of the same", desc(DXGI_SWAP_EFFECT_DISCARD, 1, 0, DXGI_FORMAT_R32G32B32A32_FLOAT), bad);
    d = desc(DXGI_SWAP_EFFECT_DISCARD, 0);
    d.SampleDesc.Count = 0;
    attempt("no buffers, no samples", d);
    d = desc(DXGI_SWAP_EFFECT_DISCARD, 1, 1);
    d.SampleDesc.Count = 0;
    attempt("a bad flag, no samples", d);
}

static void older() {
    say("-- CreateSwapChain");
    DXGI_SWAP_CHAIN_DESC d = {};
    d.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM, d.SampleDesc.Count = 1, d.BufferCount = 1;
    d.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT, d.OutputWindow = window, d.Windowed = TRUE;
    IDXGISwapChain *made = nullptr;
    auto attempt = [&](const char *what) {
        HRESULT code = factory()->CreateSwapChain(device->device, &d, &made);
        result(what, code);
        IDXGISwapChain4 *chain = nullptr;
        if (made && made->QueryInterface(&chain) == S_OK) say_desc(chain);
        drop(chain), drop(made);
        device->settle();
    };
    attempt("the client area's size");
    d.BufferDesc.RefreshRate = {60, 0}, d.BufferDesc.Width = 5;
    attempt("only a width, a rate over 0");
    d.BufferDesc = {40, 30, {60, 1}, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, (DXGI_MODE_SCANLINE_ORDER)7, (DXGI_MODE_SCALING)7};
    attempt("sRGB, an order and a scaling there is not");
    d.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD, d.BufferCount = 2, d.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    attempt("a flip");
    d.BufferDesc.Format = DXGI_FORMAT_UNKNOWN;
    attempt("no format");
    d.OutputWindow = nullptr;
    attempt("no window");
    result("no description", factory()->CreateSwapChain(device->device, nullptr, &made));
    result("no place", factory()->CreateSwapChain(device->device, &d, nullptr));
}

static void described() {
    say("-- what a chain says it is");
    for (auto kind : KINDS) {
        auto d = desc(kind, flips(kind) ? 2 : 1);
        d.Width = 0, d.AlphaMode = DXGI_ALPHA_MODE_IGNORE;
        auto made = chain(*device, window, d);
        say("%s", name(kind));
        say_desc(made);
        drop(made), device->settle();
    }
    const DXGI_SWAP_CHAIN_FULLSCREEN_DESC full = {{60, 1}, DXGI_MODE_SCANLINE_ORDER_PROGRESSIVE, DXGI_MODE_SCALING_CENTERED, TRUE};
    auto d = desc(DXGI_SWAP_EFFECT_DISCARD, 1, 2, DXGI_FORMAT_B8G8R8A8_UNORM);
    IDXGISwapChain1 *made = nullptr;
    IDXGISwapChain4 *chain = nullptr;
    result("with a rate", factory()->CreateSwapChainForHwnd(device->device, window, &d, &full, nullptr, &made));
    made->QueryInterface(&chain);
    say_desc(chain);
    drop(chain), drop(made), device->settle();
    HWND whole = window;
    window = judge::window(0, 0);
    d = desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 2);
    d.Width = 0;
    chain = ::chain(*device, window, d);
    say("of an empty window");
    say_desc(chain);
    drop(chain), device->settle();
    DestroyWindow(window);
    window = whole;
}

static void one_window() {
    say("-- chains of one window");
    IDXGISwapChain4 *first, *second, *third;
    result("a flip", make(*device, window, desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 2), &first));
    result("another", make(*device, window, desc(DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, 2), &second));
    result("an older kind", make(*device, window, desc(DXGI_SWAP_EFFECT_DISCARD, 1), &third));
    drop(first);
    result("the first is gone", make(*device, window, desc(DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, 2), &second));
    drop(second), drop(third), device->settle();
    result("two older ones", make(*device, window, desc(DXGI_SWAP_EFFECT_DISCARD, 1), &first));
    result("the other", make(*device, window, desc(DXGI_SWAP_EFFECT_DISCARD, 1), &second));
    drop(first), drop(second), device->settle();
    HWND child = CreateWindowExW(0, L"STATIC", L"", WS_CHILD, 0, 0, 20, 10, window, nullptr, nullptr, nullptr);
    result("of a window in it", make(*device, child, desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 2), &first));
    result("and of itself", make(*device, window, desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 2), &second));
    drop(first), drop(second), device->settle();
}

static void twelve() {
    say("-- for Direct3D 12's queue");
    Device queue(Device::QUEUE);
    auto attempt = [&](const char *what, const DXGI_SWAP_CHAIN_DESC1 &d) {
        IDXGISwapChain4 *made;
        result(what, make(queue, window, d, &made));
        drop(made);
    };
    for (auto kind : KINDS) attempt(name(kind), desc(kind, 3));
    attempt("sRGB", desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 3, 0, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB));
    attempt("format 89", desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 3, 0, DXGI_FORMAT_R10G10B10_XR_BIAS_A2_UNORM));
    attempt("sixteen buffers", desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 16));
}

int main() {
    Device own;
    device = &own;
    window = judge::window(64, 64);
    order();
    say("-- one thing changed");
    TABLE("format", d.Format = (DXGI_FORMAT)value, 0, 2, 10, 11, 24, 27, 28, 29, 61, 71, 85, 86, 87, 88, 89, 91);
    TABLE("buffers", d.BufferCount = value, 0, 1, 2, 3, 16, 17);
    TABLE("samples", d.SampleDesc.Count = value, 0, 2, 3, 4, 8);
    TABLE("quality", d.SampleDesc.Quality = value, 1);
    TABLE("scaling", d.Scaling = (DXGI_SCALING)value, 1, 2, 3);
    TABLE("alpha", d.AlphaMode = (DXGI_ALPHA_MODE)value, 1, 2, 3, 4);
    TABLE("usage", d.BufferUsage = value, 0, 0x10, 0x40, 0x100, 0x200, 0x400, 0x430);
    TABLE("flag", d.Flags = value, 1, 2, 4, 8, 0x10, 0x20, 0x40, 0x80, 0x100, 0x200, 0x400, 0x800, 0x1000, 0x2000);
    TABLE("flag on BGRA", (d.Flags = value, d.Format = DXGI_FORMAT_B8G8R8A8_UNORM), 4);
    auto wide = desc(DXGI_SWAP_EFFECT_DISCARD, 1, 0, DXGI_FORMAT_R10G10B10_XR_BIAS_A2_UNORM);
    wide.SampleDesc.Count = 4;
    attempt("format 89 with samples", wide);
    attempt("kind 2", desc((DXGI_SWAP_EFFECT)2, 2));
    attempt("kind 5", desc((DXGI_SWAP_EFFECT)5, 2));
    older(), described(), one_window(), twelve();
}
