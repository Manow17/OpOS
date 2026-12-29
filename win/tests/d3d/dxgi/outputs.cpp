// The screen's output and its modes. Screens differ, so what is printed is
// what holds for all of them. (Asking makes no device.)
// waits: 113
#include "chains.h"
#include <vector>

static bool in_order(const DXGI_MODE_DESC &a, const DXGI_MODE_DESC &b) {
    if (a.Width != b.Width) return a.Width < b.Width;
    if (a.Height != b.Height) return a.Height < b.Height;
    return a.RefreshRate.Denominator != b.RefreshRate.Denominator || a.RefreshRate.Numerator <= b.RefreshRate.Numerator;
}

static void closest(IDXGIOutput *output, const char *what, UINT width, UINT height, DXGI_RATIONAL rate, DXGI_FORMAT format) {
    DXGI_MODE_DESC like = {}, found = {};
    like.Width = width, like.Height = height, like.RefreshRate = rate, like.Format = format;
    HRESULT code = output->FindClosestMatchingMode(&like, &found, nullptr);
    if (width == 0 || width > 9999) say("%s: %08lx", what, (unsigned long)code);
    else say("%s: %08lx %ux%u, format %u", what, (unsigned long)code, found.Width, found.Height, found.Format);
}

int main() {
    IDXGIOutput6 *output = nullptr;
    IDXGIAdapter *adapter = nullptr;
    for (UINT at = 0; !output && factory()->EnumAdapters(at, &adapter) == S_OK; at++) {
        IDXGIOutput *any = nullptr;
        if (adapter->EnumOutputs(0, &any) == S_OK) any->QueryInterface(&output), any->Release();
        if (!output) drop(adapter);
    }
    if (!output) judge::end(judge::FAILED_CALL, "no screen");

    DXGI_OUTPUT_DESC desc = {};
    DXGI_OUTPUT_DESC1 desc1 = {};
    result("GetDesc", output->GetDesc(&desc));
    result("GetDesc1", output->GetDesc1(&desc1));
    MONITORINFOEXW about;
    about.cbSize = sizeof about;
    const BOOL known = GetMonitorInfoW(desc.Monitor, &about);
    say("user32's monitor: %d, name %d, place %d, primary %d", known, !wcscmp(about.szDevice, desc.DeviceName), !memcmp(&about.rcMonitor, &desc.DesktopCoordinates, sizeof(RECT)), (int)about.dwFlags);
    say("attached %d, rotation %u", desc.AttachedToDesktop, desc.Rotation);
    say("the same twice: %d %d", !wcscmp(desc.DeviceName, desc1.DeviceName), desc.Monitor == desc1.Monitor);
    result("GetDesc1", output->GetDesc1(nullptr));

    IDXGIAdapter *parent = nullptr;
    result("GetParent", output->GetParent(IID_PPV_ARGS(&parent)));
    say("the adapter itself: %d", parent == adapter);
    drop(parent);

    UINT count = 0;
    result("no count", output->GetDisplayModeList(DXGI_FORMAT_R8G8B8A8_UNORM, 0, nullptr, nullptr));
    result("how many", output->GetDisplayModeList(DXGI_FORMAT_R8G8B8A8_UNORM, 0, &count, nullptr));
    std::vector<DXGI_MODE_DESC> modes(count);
    result("the list", output->GetDisplayModeList(DXGI_FORMAT_R8G8B8A8_UNORM, 0, &count, modes.data()));
    bool ordered = true, plain = true;
    for (UINT i = 0; i < count; i++) {
        ordered = ordered && (i == 0 || in_order(modes[i - 1], modes[i]));
        plain = plain && modes[i].ScanlineOrdering == DXGI_MODE_SCANLINE_ORDER_PROGRESSIVE && modes[i].Format == DXGI_FORMAT_R8G8B8A8_UNORM && modes[i].RefreshRate.Denominator;
    }
    say("some: %d, in order: %d, plain: %d", count > 1, ordered, plain);
    say("starts with %ux%u", modes[0].Width, modes[0].Height);
    UINT one = 1;
    DXGI_MODE_DESC first = {};
    result("room for one", output->GetDisplayModeList(DXGI_FORMAT_R8G8B8A8_UNORM, 0, &one, &first));
    say("got %u, the first: %d", one, !memcmp(&first, &modes[0], sizeof first));
    for (UINT format : {28, 87, 10, 24, 29, 91, 89, 2, 11, 85, 86, 88, 0, 27, 71}) {
        UINT n = 0, stretched = 0;
        HRESULT code = output->GetDisplayModeList((DXGI_FORMAT)format, 0, &n, nullptr);
        output->GetDisplayModeList((DXGI_FORMAT)format, DXGI_ENUM_MODES_SCALING, &stretched, nullptr);
        say("format %u: %08lx, as many %d, none %d, more when stretched %d", format, (unsigned long)code, n == count, n == 0, stretched > n);
    }

    const DXGI_RATIONAL any = {0, 0};
    const DXGI_FORMAT rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    closest(output, "the desktop's", 0, 0, any, rgba);
    closest(output, "800x600", 800, 600, any, rgba);
    closest(output, "801x601", 801, 601, {60, 1}, rgba);
    closest(output, "1x1", 1, 1, any, rgba);
    closest(output, "larger than any", 99999, 99999, any, rgba);
    closest(output, "without a height", 800, 0, any, rgba);
    closest(output, "a rate over 0", 800, 600, {60, 0}, rgba);
    closest(output, "BGRA", 800, 600, any, DXGI_FORMAT_B8G8R8A8_UNORM);
    closest(output, "sRGB", 800, 600, any, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB);
    closest(output, "floats", 800, 600, any, DXGI_FORMAT_R32G32B32A32_FLOAT);
    closest(output, "no format", 800, 600, any, DXGI_FORMAT_UNKNOWN);
    result("nothing asked", output->FindClosestMatchingMode(nullptr, &first, nullptr));
    result("no place", output->FindClosestMatchingMode(&modes[0], nullptr, nullptr));

    result("WaitForVBlank", output->WaitForVBlank());
    result("SetGammaControl", output->SetGammaControl(nullptr));
    result("SetDisplaySurface", output->SetDisplaySurface(nullptr));
    result("GetDisplaySurfaceData", output->GetDisplaySurfaceData(nullptr));
    DXGI_FRAME_STATISTICS statistics;
    result("GetFrameStatistics", output->GetFrameStatistics(&statistics));
    UINT flags = 0;
    say("overlays: %d", output->SupportsOverlays());
    result("CheckOverlaySupport", output->CheckOverlaySupport(rgba, nullptr, &flags));
    result("CheckHardwareCompositionSupport", output->CheckHardwareCompositionSupport(nullptr));
    say("left: %lu", output->Release());
    say("left: %lu", adapter->Release());
}
