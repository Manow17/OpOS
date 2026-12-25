// Direct3D 12 for the judge: a device with a queue and a list, and pictures of
// its textures.
#pragma once
#include "judge.h"
#pragma comment(lib, "d3d12.lib")
#pragma comment(lib, "dxgi.lib")

namespace judge {

inline IDXGIAdapter *warp() {
    IDXGIFactory4 *factory = nullptr;
    IDXGIAdapter *adapter = nullptr;
    need("CreateDXGIFactory1", CreateDXGIFactory1(IID_PPV_ARGS(&factory)));
    need("EnumWarpAdapter", factory->EnumWarpAdapter(IID_PPV_ARGS(&adapter)));
    factory->Release();
    return adapter;
}

inline ID3D12Device *twelve() {
    IDXGIAdapter *adapter = warp();
    ID3D12Device *device = nullptr;
    need("D3D12CreateDevice", D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, IID_PPV_ARGS(&device)));
    adapter->Release();
    return device;
}

inline D3D12_RESOURCE_BARRIER transition(ID3D12Resource *resource, D3D12_RESOURCE_STATES from, D3D12_RESOURCE_STATES to) {
    D3D12_RESOURCE_BARRIER barrier = {};
    barrier.Transition = {resource, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, from, to};
    return barrier;
}

// A direct queue and one list, open; `run` executes it, waits and opens it again.
struct Queue {
    ID3D12Device *device;
    ID3D12CommandQueue *queue = nullptr;
    ID3D12CommandAllocator *memory = nullptr;
    ID3D12GraphicsCommandList *list = nullptr;
    ID3D12Fence *fence = nullptr;
    UINT64 done = 0;

    explicit Queue(ID3D12Device *device) : device(device) {
        const D3D12_COMMAND_QUEUE_DESC direct = {D3D12_COMMAND_LIST_TYPE_DIRECT};
        need("CreateCommandQueue", device->CreateCommandQueue(&direct, IID_PPV_ARGS(&queue)));
        need("CreateCommandAllocator", device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&memory)));
        need("CreateCommandList", device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, memory, nullptr, IID_PPV_ARGS(&list)));
        need("CreateFence", device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fence)));
    }
    ~Queue() { fence->Release(), list->Release(), memory->Release(), queue->Release(); }
    Queue(const Queue &) = delete;

    void run() {
        need("Close", list->Close());
        ID3D12CommandList *const lists[] = {list};
        queue->ExecuteCommandLists(1, lists);
        need("Signal", queue->Signal(fence, ++done));
        need("SetEventOnCompletion", fence->SetEventOnCompletion(done, nullptr)); // null: it waits here
        need("Reset", memory->Reset());
        need("Reset", list->Reset(memory, nullptr));
    }

    // Of a texture in R8G8B8A8 that is in `state` and stays there. Runs the list.
    void picture(const char *name, ID3D12Resource *texture, D3D12_RESOURCE_STATES state, int steps = 1) {
        const D3D12_RESOURCE_DESC desc = texture->GetDesc();
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT place;
        UINT64 size;
        device->GetCopyableFootprints(&desc, 0, 1, 0, &place, nullptr, nullptr, &size);
        D3D12_HEAP_PROPERTIES readback = {D3D12_HEAP_TYPE_READBACK};
        D3D12_RESOURCE_DESC plain = {};
        plain.Dimension = D3D12_RESOURCE_DIMENSION_BUFFER, plain.Width = size, plain.Height = 1, plain.DepthOrArraySize = 1;
        plain.MipLevels = 1, plain.SampleDesc.Count = 1, plain.Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
        ID3D12Resource *buffer = nullptr;
        need("CreateCommittedResource", device->CreateCommittedResource(&readback, D3D12_HEAP_FLAG_NONE, &plain, D3D12_RESOURCE_STATE_COPY_DEST, nullptr, IID_PPV_ARGS(&buffer)));

        D3D12_TEXTURE_COPY_LOCATION to = {buffer, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT}, from = {texture, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX};
        to.PlacedFootprint = place;
        const auto there = transition(texture, state, D3D12_RESOURCE_STATE_COPY_SOURCE), back = transition(texture, D3D12_RESOURCE_STATE_COPY_SOURCE, state);
        if (state != D3D12_RESOURCE_STATE_COPY_SOURCE) list->ResourceBarrier(1, &there);
        list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
        if (state != D3D12_RESOURCE_STATE_COPY_SOURCE) list->ResourceBarrier(1, &back);
        run();
        void *data = nullptr;
        need("Map", buffer->Map(0, nullptr, &data));
        judge::picture(name, (UINT)desc.Width, desc.Height, data, place.Footprint.RowPitch, steps);
        buffer->Release();
    }
};

} // namespace judge
