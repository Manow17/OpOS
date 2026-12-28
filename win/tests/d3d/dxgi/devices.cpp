// Chains of real devices: Direct3D 11's and 12's pictures through buffers
// that change their size, and the statistics of what was shown.
// waits: 113, 115, 119, 123
// check: 113-chains-with-real-devices
#include "chains.h"

static HWND window;

static void statistics(IDXGISwapChain4 *S) {
    // A window that nobody sees may have none.
    DXGI_FRAME_STATISTICS now = {};
    HRESULT code = S_OK;
    for (int i = 0; i < 5; i++) S->Present(1, 0);
    code = S->GetFrameStatistics(&now);
    LARGE_INTEGER time;
    QueryPerformanceCounter(&time);
    DXGI_SWAP_CHAIN_DESC1 d;
    S->GetDesc1(&d);
    if (!flips(d.SwapEffect)) return say("no statistics: %08lx", (unsigned long)code);
    say("statistics fit: %d", code == DXGI_ERROR_FRAME_STATISTICS_DISJOINT || (code == S_OK && now.PresentCount <= count(S) && now.SyncQPCTime.QuadPart <= time.QuadPart));
}

static void eleven() {
    say("-- Direct3D 11");
    Device device(Device::REAL);
    for (auto kind : KINDS) {
        const UINT buffers = flips(kind) ? 3 : 2;
        auto S = chain(device, window, desc(kind, buffers));
        for (UINT round = 0; round < 3; round++) {
            for (UINT frame = 1; frame <= 4; frame++) {
                auto first = buffer(S);
                device.clear(first, round * 50 + frame);
                drop(first);
                need("Present", S->Present(1, 0));
            }
            auto last = buffer(S);
            say("%s, round %u: %u", name(kind), round, device.read(last));
            drop(last), device.settle();
            need("ResizeBuffers", S->ResizeBuffers(buffers, 40 + round, 20 + round, DXGI_FORMAT_UNKNOWN, 0));
        }
        statistics(S);
        say("left: %lu", S->Release());
        device.settle();
    }
}

struct Twelve {
    ID3D12Device *device = nullptr;
    ID3D12CommandQueue *queue = nullptr;
    ID3D12CommandAllocator *memory = nullptr;
    ID3D12GraphicsCommandList *list = nullptr;
    ID3D12DescriptorHeap *targets = nullptr;
    ID3D12Resource *back = nullptr;
    ID3D12Fence *fence = nullptr;
    UINT64 value = 0;

    Twelve() {
        IDXGIAdapter *warp = nullptr;
        const D3D12_COMMAND_QUEUE_DESC direct = {};
        const D3D12_DESCRIPTOR_HEAP_DESC heap = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
        const D3D12_HEAP_PROPERTIES readable = {D3D12_HEAP_TYPE_READBACK};
        D3D12_RESOURCE_DESC bytes = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 65536, 1, 1, 1, DXGI_FORMAT_UNKNOWN, {1, 0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
        need("EnumWarpAdapter", factory()->EnumWarpAdapter(IID_PPV_ARGS(&warp)));
        need("D3D12CreateDevice", D3D12CreateDevice(warp, D3D_FEATURE_LEVEL_11_0, IID_PPV_ARGS(&device)));
        need("CreateCommandQueue", device->CreateCommandQueue(&direct, IID_PPV_ARGS(&queue)));
        need("CreateCommandAllocator", device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&memory)));
        need("CreateCommandList", device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, memory, nullptr, IID_PPV_ARGS(&list)));
        need("CreateDescriptorHeap", device->CreateDescriptorHeap(&heap, IID_PPV_ARGS(&targets)));
        need("CreateCommittedResource", device->CreateCommittedResource(&readable, D3D12_HEAP_FLAG_NONE, &bytes, D3D12_RESOURCE_STATE_COPY_DEST, nullptr, IID_PPV_ARGS(&back)));
        need("CreateFence", device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fence)));
        list->Close();
        drop(warp);
    }
    ~Twelve() { drop(fence), drop(back), drop(targets), drop(list), drop(memory), drop(queue), drop(device); }

    // Clears a buffer (unless it is only looked at) and gives its first byte.
    UINT frame(ID3D12Resource *buffer, int level) {
        D3D12_RESOURCE_BARRIER turn = {};
        turn.Transition = {buffer, 0, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET};
        need("Reset", memory->Reset());
        need("Reset", list->Reset(memory, nullptr));
        const auto target = targets->GetCPUDescriptorHandleForHeapStart();
        if (level >= 0) {
            const float n = level / 255.0f, color[4] = {n, n, n, n};
            device->CreateRenderTargetView(buffer, nullptr, target);
            list->ResourceBarrier(1, &turn);
            list->ClearRenderTargetView(target, color, 0, nullptr);
            turn.Transition.StateBefore = D3D12_RESOURCE_STATE_RENDER_TARGET;
        }
        turn.Transition.StateAfter = D3D12_RESOURCE_STATE_COPY_SOURCE;
        list->ResourceBarrier(1, &turn);
        D3D12_TEXTURE_COPY_LOCATION from = {buffer, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX}, to = {back, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
        to.PlacedFootprint.Footprint = {DXGI_FORMAT_R8G8B8A8_UNORM, 1, 1, 1, 256};
        const D3D12_BOX one = {0, 0, 0, 1, 1, 1};
        list->CopyTextureRegion(&to, 0, 0, 0, &from, &one);
        turn.Transition.StateBefore = D3D12_RESOURCE_STATE_COPY_SOURCE, turn.Transition.StateAfter = D3D12_RESOURCE_STATE_PRESENT;
        list->ResourceBarrier(1, &turn);
        need("Close", list->Close());
        ID3D12CommandList *const lists[] = {list};
        queue->ExecuteCommandLists(1, lists);
        wait();
        const BYTE *bytes = nullptr;
        need("Map", back->Map(0, nullptr, (void **)&bytes));
        const UINT is = bytes[0];
        back->Unmap(0, nullptr);
        return is;
    }

    void wait() {
        need("Signal", queue->Signal(fence, ++value));
        need("SetEventOnCompletion", fence->SetEventOnCompletion(value, nullptr));
    }
};

static void twelve() {
    say("-- Direct3D 12");
    Twelve own;
    for (auto kind : {DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_SWAP_EFFECT_FLIP_DISCARD}) {
        IDXGISwapChain1 *made = nullptr;
        IDXGISwapChain4 *S = nullptr;
        const auto d = desc(kind, 3);
        need("CreateSwapChainForHwnd", factory()->CreateSwapChainForHwnd(own.queue, window, &d, nullptr, nullptr, &made));
        need("IDXGISwapChain4", made->QueryInterface(&S));
        drop(made);
        for (UINT round = 0; round < 3; round++) {
            ID3D12Resource *buffers[3];
            for (UINT i = 0; i < 3; i++) need("GetBuffer", S->GetBuffer(i, IID_PPV_ARGS(&buffers[i])));
            for (UINT n = 1; n <= 5; n++) {
                const UINT at = S->GetCurrentBackBufferIndex(), is = own.frame(buffers[at], round * 50 + n);
                say("%s, round %u: buffer %u has %u", name(kind), round, at, is);
                need("Present", S->Present(1, 0));
            }
            const UINT at = S->GetCurrentBackBufferIndex();
            const UINT kept = own.frame(buffers[at], -1);
            if (kind == DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL) say("buffer %u kept %u", at, kept);
            own.wait();
            for (auto &b : buffers) drop(b);
            need("ResizeBuffers", S->ResizeBuffers(3, 40 + round, 20 + round, DXGI_FORMAT_UNKNOWN, 0));
        }
        statistics(S);
        own.wait();
        say("left: %lu", S->Release());
    }
}

int main() {
    window = judge::window(64, 64);
    eleven(), twelve();
}
