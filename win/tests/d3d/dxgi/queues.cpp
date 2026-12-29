// Chains of a Direct3D 12 queue: which there are, how their buffers go
// round, and what sizing them takes.
// waits: 113, 119
#include "chains.h"

static HWND window;
static IUnknown *queue;

static void kinds() {
    say("-- which there are");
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

static void presents() {
    say("-- the buffers go round");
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

static void size(IDXGISwapChain4 *S, const char *what) {
    const HRESULT code = S->ResizeBuffers(0, 20, 10, DXGI_FORMAT_UNKNOWN, 0);
    result(what, code);
    if (code == S_OK) say_size(S);
}

static void sizes() {
    say("-- sizes");
    auto S = chain(queue, window, desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 3));
    IUnknown *one = nullptr, *two = nullptr;
    need("GetBuffer", S->GetBuffer(0, IID_PPV_ARGS(&one)));
    need("GetBuffer", S->GetBuffer(1, IID_PPV_ARGS(&two)));
    size(S, "two held");
    drop(one);
    size(S, "one held");
    drop(two);
    need("Present", S->Present(0, 0));
    size(S, "none");
    say("index %u", S->GetCurrentBackBufferIndex());
    const UINT ones[] = {1, 1, 1}, zeros[] = {0, 0, 0};
    IUnknown *queues[] = {queue, queue, queue};
    result("with queues", S->ResizeBuffers1(3, 32, 16, DXGI_FORMAT_UNKNOWN, 0, ones, queues));
    result("for no node", S->ResizeBuffers1(3, 32, 16, DXGI_FORMAT_UNKNOWN, 0, zeros, queues));
    result("without nodes", S->ResizeBuffers1(3, 32, 16, DXGI_FORMAT_UNKNOWN, 0, nullptr, queues));
    result("without queues", S->ResizeBuffers1(3, 32, 16, DXGI_FORMAT_UNKNOWN, 0, ones, nullptr));
    say_size(S);
    drop(S);
}

int main() {
    window = judge::window(64, 64);
    queue = make_queue();
    kinds(), presents(), sizes();
    drop(queue);
}
