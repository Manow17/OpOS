// Full screen: the window, its messages, Alt+Enter, and back.
//
// On Windows it would take the whole screen of whoever sits there, so there
// nothing happens: the program says what Microsoft documents. In OpOS it
// does it, and says what it sees.
// waits: 113, 115
#include "chains.h"

static bool in_opos() {
    wchar_t dll[MAX_PATH] = L"", system[MAX_PATH] = L"";
    GetModuleFileNameW(GetModuleHandleW(L"opd3d.dll"), dll, MAX_PATH);
    GetSystemDirectoryW(system, MAX_PATH);
    return judge::ours() && !_wcsnicmp(dll, system, wcslen(system));
}

static UINT sized = 0, width = 0, height = 0;

static LRESULT CALLBACK proc(HWND window, UINT message, WPARAM w, LPARAM l) {
    if (message == WM_SIZE) sized++, width = LOWORD(l), height = HIWORD(l);
    return DefWindowProcW(window, message, w, l);
}

static void pump() {
    MSG m;
    while (PeekMessageW(&m, nullptr, 0, 0, PM_REMOVE)) DispatchMessageW(&m);
}

// What must be, and whether it is.
static bool real;
template <class Fact> static void fact(const char *what, Fact is) { say("%s: %d", what, real ? (int)is() : 1); }
template <class Act> static HRESULT act(const char *what, Act act) {
    const HRESULT code = real ? act() : S_OK;
    pump();
    return result(what, code);
}

int main() {
    real = in_opos();
    Device device;
    WNDCLASSW kind = {};
    kind.lpfnWndProc = proc, kind.hInstance = GetModuleHandleW(nullptr), kind.lpszClassName = L"full";
    RegisterClassW(&kind);
    const RECT place = {40, 50, 340, 250};
    HWND window = CreateWindowExW(0, L"full", L"full", WS_OVERLAPPEDWINDOW, place.left, place.top, 300, 200, nullptr, nullptr, kind.hInstance, nullptr);
    const LONG style = GetWindowLongW(window, GWL_STYLE);
    if (real) ShowWindow(window, SW_SHOW), SetForegroundWindow(window), pump();
    auto S = chain(device, window, desc(DXGI_SWAP_EFFECT_FLIP_DISCARD, 2, DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH));
    const LONG W = GetSystemMetrics(SM_CXSCREEN), H = GetSystemMetrics(SM_CYSCREEN);

    auto is_full = [&] {
        BOOL full = FALSE;
        S->GetFullscreenState(&full, nullptr);
        return full == TRUE;
    };
    auto covers = [&] {
        RECT r;
        GetClientRect(window, &r);
        return r.right == W && r.bottom == H && !(GetWindowLongW(window, GWL_STYLE) & WS_CAPTION);
    };
    auto as_before = [&] {
        RECT r;
        GetWindowRect(window, &r);
        return EqualRect(&r, &place) && !((GetWindowLongW(window, GWL_STYLE) ^ style) & WS_CAPTION);
    };

    say("-- by the program");
    sized = 0;
    act("full screen", [&] { return S->SetFullscreenState(TRUE, nullptr); });
    fact("it says so", is_full);
    fact("the window covers the screen", covers);
    fact("and was told its size", [&] { return sized != 0 && width == (UINT)W && height == (UINT)H; });
    fact("its description says so", [&] {
        DXGI_SWAP_CHAIN_DESC d;
        S->GetDesc(&d);
        return !d.Windowed;
    });
    fact("on an output", [&] {
        IDXGIOutput *output = nullptr;
        BOOL full;
        S->GetFullscreenState(&full, &output);
        const bool is = output != nullptr;
        drop(output);
        return is;
    });
    act("sized", [&] { return S->ResizeBuffers(0, 0, 0, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH); });
    fact("its buffers are the screen's size", [&] {
        DXGI_SWAP_CHAIN_DESC1 d;
        S->GetDesc1(&d);
        return d.Width == (UINT)W && d.Height == (UINT)H;
    });
    act("shown", [&] { return S->Present(1, 0); });
    auto gamma = [&](float top) {
        static DXGI_GAMMA_CONTROL ramp;
        IDXGIOutput *output = nullptr;
        BOOL full;
        for (int i = 0; i < 1025; i++) ramp.GammaCurve[i] = {top * i / 1024, top * i / 1024, top * i / 1024};
        S->GetFullscreenState(&full, &output);
        const HRESULT code = output ? output->SetGammaControl(&ramp) : E_FAIL;
        drop(output);
        return code;
    };
    act("darker", [&] { return gamma(0.5f); });
    act("shown", [&] { return S->Present(1, 0); });
    act("as before", [&] { return gamma(1); });
    act("shown", [&] { return S->Present(1, 0); });
    act("again full screen", [&] { return S->SetFullscreenState(TRUE, nullptr); });
    act("a window", [&] { return S->SetFullscreenState(FALSE, nullptr); });
    fact("it says so", [&] { return !is_full(); });
    fact("where it was", as_before);

    say("-- by Alt+Enter");
    auto press = [&] {
        if (real) PostMessageW(window, WM_SYSKEYDOWN, VK_RETURN, 0x20000001);
        pump();
    };
    press();
    fact("full screen", [&] { return is_full() && covers(); });
    press();
    fact("a window", [&] { return !is_full() && as_before(); });
    result("not for this one", factory()->MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER));
    press();
    fact("still a window", [&] { return !is_full(); });
    result("again", factory()->MakeWindowAssociation(window, 0));
    press();
    fact("full screen", is_full);
    act("a window", [&] { return S->SetFullscreenState(FALSE, nullptr); });

    say("left: %lu", S->Release());
    press();
    fact("nobody listens any more", as_before);
}
