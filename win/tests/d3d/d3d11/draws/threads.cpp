// Direct3D 11: three threads for a minute: one records command lists, one
// creates and gives back, one runs the lists, presents and looks at the
// pictures. The window is never shown. Under the multithread lock a fourth draws with the same context.
// waits: 113, 114, 115
// shader: quad vs_5_0
// shader: flat ps_5_0
#include "drawing.h"
#include "window.h"
#include <atomic>
#include <mutex>
#include <queue>
#include <thread>

static Start start;

const ULONGLONG LONG_ENOUGH = 60000;

struct Work {
    ID3D11CommandList *list;
    ID3D11Texture2D *into;
    UINT colour;
};

static std::mutex door;
static std::queue<Work> waiting;
static std::queue<ID3D11Texture2D *> made;
static std::atomic<bool> over{false};
static std::atomic<UINT> wrong{0}, runs{0}, creations{0}, locked{0};

static UINT colour(UINT i) { return 0xff000000u | i * 0x01020307u >> 1 & 0xffffff; }

static void create() {
    for (UINT i = 0; !over; i++) {
        std::vector<UINT> texels(256, colour(i));
        const D3D11_SUBRESOURCE_DATA data = {texels.data(), 64};
        ID3D11Texture2D *one = texture(16, 16, {}, &data);
        ID3D11Buffer *other = buffer(1024, D3D11_BIND_VERTEX_BUFFER, std::vector<UINT>(256, i).data());
        shown(one)->Release(), other->Release(), creations++;
        std::unique_lock<std::mutex> in(door);
        if (made.size() < 64) made.push(one);
        else in.unlock(), one->Release(), Sleep(1);
    }
}

static void record() {
    ID3D11DeviceContext *with = nullptr;
    need("CreateDeferredContext", device->CreateDeferredContext(0, &with));
    ID3D11VertexShader *corners = vertex(quad);
    ID3D11PixelShader *plain = pixel(flat);
    ID3D11RasterizerState *all = raster(D3D11_CULL_NONE);
    ID3D11Buffer *place = buffer(sizeof(Quad), D3D11_BIND_CONSTANT_BUFFER, nullptr, D3D11_USAGE_DYNAMIC);
    for (UINT i = 0; !over; i++) {
        ID3D11Texture2D *into = nullptr;
        {
            std::lock_guard<std::mutex> in(door);
            if (!made.empty() && waiting.size() < 16) into = made.front(), made.pop();
        }
        if (!into) { Sleep(1); continue; }
        ID3D11RenderTargetView *view = target(into);
        const D3D11_VIEWPORT port = {0, 0, 16, 16, 0, 1};
        const float black[4] = {0, 0, 0, 1};
        with->ClearRenderTargetView(view, black), with->OMSetRenderTargets(1, &view, nullptr), with->RSSetViewports(1, &port), with->RSSetState(all);
        with->VSSetShader(corners, nullptr, 0), with->PSSetShader(plain, nullptr, 0), with->VSSetConstantBuffers(0, 1, &place), with->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        // The left half is red as often as the number says, the last time blue.
        for (UINT k = 0; k <= i % 5; k++) {
            const Quad one = {1, 1, -1, 0, 0.5f, 0.5f, 1, 1, 0, 0, k == i % 5 ? 1.0f : 0.5f, 1};
            D3D11_MAPPED_SUBRESOURCE m;
            need("Map", with->Map(place, 0, D3D11_MAP_WRITE_DISCARD, 0, &m));
            memcpy(m.pData, &one, sizeof one);
            with->Unmap(place, 0), with->Draw(4, 0);
        }
        ID3D11CommandList *list = nullptr;
        need("FinishCommandList", with->FinishCommandList(i % 2, &list));
        view->Release();
        std::lock_guard<std::mutex> in(door);
        waiting.push({list, into, i});
    }
}

// Beside the thread that presents, one that enters the same context.
static void enter(ID3D11Multithread *lock) {
    ID3D11Buffer *a = buffer(256, D3D11_BIND_VERTEX_BUFFER), *b = buffer(256, 0, nullptr, D3D11_USAGE_STAGING);
    for (UINT i = 0; !over; i++) {
        const std::vector<UINT> data(64, i);
        lock->Enter();
        context->UpdateSubresource(a, 0, nullptr, data.data(), 0, 0), context->CopyResource(b, a);
        D3D11_MAPPED_SUBRESOURCE m;
        need("Map", context->Map(b, 0, D3D11_MAP_READ, 0, &m));
        if (((UINT *)m.pData)[63] != i) wrong++;
        context->Unmap(b, 0);
        lock->Leave();
        locked++, Sleep(2);
    }
}

int main() {
    ID3D11Multithread *lock = also<ID3D11Multithread>(context);
    say("protected: %d, before %d, now %d", lock->GetMultithreadProtected(), lock->SetMultithreadProtected(TRUE), lock->GetMultithreadProtected());
    std::thread creates(create), records(record), enters(enter, lock);
    IDXGISwapChain1 *chain = hidden(DXGI_SWAP_EFFECT_FLIP_DISCARD, 3);
    ID3D11Texture2D *back = nullptr;
    need("GetBuffer", chain->GetBuffer(0, IID_PPV_ARGS(&back)));
    ID3D11Texture2D *read = texture(16, 16, {DXGI_FORMAT_R8G8B8A8_UNORM, 0, 1, 1, 1, D3D11_USAGE_STAGING});
    const ULONGLONG begin = GetTickCount64();
    while (GetTickCount64() - begin < LONG_ENOUGH) {
        Work work = {};
        {
            std::lock_guard<std::mutex> in(door);
            if (!waiting.empty()) work = waiting.front(), waiting.pop();
        }
        if (!work.list) { Sleep(0); continue; }
        context->ExecuteCommandList(work.list, runs % 2);
        lock->Enter();
        context->CopyResource(read, work.into);
        D3D11_MAPPED_SUBRESOURCE m;
        need("Map", context->Map(read, 0, D3D11_MAP_READ, 0, &m));
        const UINT *row = (const UINT *)((const BYTE *)m.pData + 7 * m.RowPitch);
        // A quad's blue goes from 1 on its left to 0 on its right.
        if (row[15] != 0xff000000u || (row[1] & 0xffff) || !(row[1] >> 16 & 255)) wrong++;
        context->Unmap(read, 0);
        lock->Leave();
        const D3D11_BOX box = {0, 0, 0, 16, 16, 1};
        context->CopySubresourceRegion(back, 0, runs % 4 * 16, runs / 4 % 4 * 16, 0, work.into, 0, &box);
        if (FAILED(chain->Present(0, 0))) wrong++;
        work.list->Release(), work.into->Release(), runs++;
    }
    over = true;
    creates.join(), records.join(), enters.join();
    fprintf(stderr, "%u lists, %u creations, %u times entered\n", runs.load(), creations.load(), locked.load());
    say("wrong: %u, enough of each: %d", wrong.load(), runs > 100 && creations > 100 && locked > 100);
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
