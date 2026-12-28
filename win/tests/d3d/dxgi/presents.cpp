// Present and Present1: flags, damage, what counts, and which picture each
// buffer has afterwards.
// waits: 113, 115
#include "chains.h"

static HWND window;

static UINT PresentIt(IDXGISwapChain4 *S, UINT interval, UINT flags) { return (UINT)S->Present(interval, flags); }

static void flags(Device &device, DXGI_SWAP_EFFECT kind, UINT made_with) {
    say("-- flags: %s, made with %x", name(kind), made_with);
    auto S = chain(device, window, desc(kind, flips(kind) ? 3 : 1, made_with));
    say("intervals 4, 5: %08x %08x, a test %08x", PresentIt(S, 4, DXGI_PRESENT_TEST), PresentIt(S, 5, 0), PresentIt(S, 5, DXGI_PRESENT_TEST));
    result("first", S->Present(0, 0));
    for (UINT flag : {0x1u, 0x2u, 0x4u, 0x8u, 0x10u, 0x20u, 0x40u, 0x80u, 0x100u, 0x200u, 0x400u, 0x800u, 0x1000u, 0x3u, 0x5u, 0x9u, 0x6u, 0x7u, 0xau, 0xcu, 0x208u}) {
        const UINT before = count(S);
        if (flag & DXGI_PRESENT_DO_NOT_WAIT) Sleep(100); // nothing is on its way
        const UINT now = PresentIt(S, 0, flag), later = PresentIt(S, 1, flag & ~8u);
        say("%x: %08x, interval 1 %08x, counted %u", flag, now, later, count(S) - before);
    }
    drop(S), device.settle();
}

static void damage(Device &device, DXGI_SWAP_EFFECT kind) {
    say("-- damage: %s", name(kind));
    auto S = chain(device, window, desc(kind, flips(kind) ? 2 : 1));
    RECT part = {0, 0, 8, 8}, large = {0, 0, 100, 100}, empty = {4, 4, 4, 4}, outside = {-1, 0, 4, 4}, turned = {8, 8, 0, 0}, whole = {0, 0, 32, 16};
    RECT many[40];
    for (auto &r : many) r = part;
    POINT down = {0, 1}, up = {-3, -1}, away = {30, 0};
    auto shown = [&](const char *what, UINT count, RECT *rects, RECT *moved, POINT *by, UINT flags = 0) {
        DXGI_PRESENT_PARAMETERS how = {count, rects, moved, by};
        result(what, S->Present1(0, flags, &how));
    };
    shown("before any present", 1, &part, nullptr, nullptr);
    shown("nothing said", 0, nullptr, nullptr, nullptr);
    shown("a part", 1, &part, nullptr, nullptr);
    shown("all of it", 1, &whole, nullptr, nullptr);
    shown("forty", 40, many, nullptr, nullptr);
    shown("too large", 1, &large, nullptr, nullptr);
    shown("empty", 1, &empty, nullptr, nullptr);
    shown("outside", 1, &outside, nullptr, nullptr);
    shown("turned around", 1, &turned, nullptr, nullptr);
    shown("moved", 0, nullptr, &part, &down);
    shown("moved up", 0, nullptr, &part, &up);
    shown("moved, and a part", 1, &part, &part, &up);
    shown("moved outside", 0, nullptr, &part, &away);
    shown("a large one moved", 0, nullptr, &large, &down);
    shown("moved by nothing", 0, nullptr, &part, nullptr);
    shown("nothing moved", 0, nullptr, nullptr, &down);
    shown("a test of a part", 1, &part, nullptr, nullptr, DXGI_PRESENT_TEST);
    shown("a part once more", 1, &part, nullptr, nullptr, DXGI_PRESENT_DO_NOT_SEQUENCE);
    shown("all once more", 0, nullptr, nullptr, nullptr, DXGI_PRESENT_DO_NOT_SEQUENCE);
    say("counted %u", count(S));
    result("another size", S->ResizeBuffers(0, 32, 16, DXGI_FORMAT_UNKNOWN, 0));
    shown("a part, at once", 1, &part, nullptr, nullptr);
    drop(S), device.settle();
}

// Frame n is n in every channel; six of them.
static void contents(Device &device, DXGI_SWAP_EFFECT kind, UINT buffers) {
    auto S = chain(device, window, desc(kind, buffers));
    for (UINT frame = 1; frame <= 6; frame++) {
        auto first = buffer(S);
        device.clear(first, frame * 10);
        need("Present", S->Present(frame & 1, 0));
        drop(first);
    }
    char text[100];
    int at = sprintf_s(text, "%s x%u, index %u:", name(kind), buffers, S->GetCurrentBackBufferIndex());
    for (UINT i = 0; i < buffers; i++) {
        ID3D11Texture2D *one = nullptr;
        // (Of the kinds that discard only the first may be looked at.)
        if (FAILED(S->GetBuffer(i, IID_PPV_ARGS(&one)))) at += sprintf_s(text + at, sizeof text - at, " none");
        else at += sprintf_s(text + at, sizeof text - at, " %u", device.read(one));
        drop(one);
    }
    say("%s", text);
    drop(S), device.settle();
}

static void bound(Device &device, DXGI_SWAP_EFFECT kind) {
    auto S = chain(device, window, desc(kind, 2));
    auto one = buffer(S);
    auto after = [&](UINT flags) {
        device.bind(one);
        const HRESULT code = S->Present(0, flags);
        say("%s, present %x: %08lx, still bound %d, counted %u, the same buffer %d", name(kind), flags, (unsigned long)code, device.bound(), count(S), [&] {
            auto now = buffer(S);
            const bool same = now == one;
            drop(now);
            return same;
        }());
    };
    after(DXGI_PRESENT_DO_NOT_SEQUENCE), after(DXGI_PRESENT_TEST), after(0), after(DXGI_PRESENT_DO_NOT_SEQUENCE), after(DXGI_PRESENT_TEST), after(DXGI_PRESENT_RESTART);
    drop(one), drop(S), device.settle();
}

static void twelve() {
    say("-- Direct3D 12's buffers go round");
    Device queue(Device::QUEUE);
    auto S = chain(queue, window, desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 3));
    IUnknown *buffers[3] = {};
    for (UINT i = 0; i < 3; i++) need("GetBuffer", S->GetBuffer(i, IID_PPV_ARGS(&buffers[i])));
    say("all others: %d", buffers[0] != buffers[1] && buffers[1] != buffers[2] && buffers[0] != buffers[2]);
    for (UINT flags : {0u, 0u, (UINT)DXGI_PRESENT_TEST, 0u, (UINT)DXGI_PRESENT_DO_NOT_SEQUENCE, 0u}) {
        const UINT before = S->GetCurrentBackBufferIndex();
        const HRESULT code = S->Present(0, flags);
        say("%x: %08lx, %u to %u", flags, (unsigned long)code, before, S->GetCurrentBackBufferIndex());
    }
    for (UINT i = 0; i < 3; i++) {
        IUnknown *again = nullptr;
        S->GetBuffer(i, IID_PPV_ARGS(&again));
        say("%u is itself: %d", i, again == buffers[i]);
        drop(again), drop(buffers[i]);
    }
    drop(S);
}

int main() {
    Device device;
    window = judge::window(64, 64);
    for (auto kind : KINDS) flags(device, kind, 0);
    flags(device, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING);
    for (auto kind : KINDS) damage(device, kind);
    say("-- contents");
    for (auto kind : KINDS)
        for (UINT buffers : {1u, 2u, 3u, 5u})
            if (buffers > 1 || !flips(kind)) contents(device, kind, buffers);
    say("-- what is drawn into");
    for (auto kind : KINDS) bound(device, kind);
    twelve();
}
