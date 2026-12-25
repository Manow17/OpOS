// Direct3D 12: a device, a triangle over a cleared target, and its picture.
// waits: 118, 119
// shader: corners vs_6_0
// shader: colours ps_6_0
#include "../helpers/twelve.h"
#include <shaders.h>

int main() {
    ID3D12Device *device = judge::twelve();
    judge::Queue queue(device);

    const D3D12_ROOT_SIGNATURE_DESC nothing = {};
    ID3DBlob *bytes = nullptr;
    ID3D12RootSignature *root = nullptr;
    need("D3D12SerializeRootSignature", D3D12SerializeRootSignature(&nothing, D3D_ROOT_SIGNATURE_VERSION_1, &bytes, nullptr));
    need("CreateRootSignature", device->CreateRootSignature(0, bytes->GetBufferPointer(), bytes->GetBufferSize(), IID_PPV_ARGS(&root)));
    D3D12_GRAPHICS_PIPELINE_STATE_DESC how = {};
    how.pRootSignature = root, how.VS = {corners, sizeof corners}, how.PS = {colours, sizeof colours};
    how.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL, how.SampleMask = ~0u;
    how.RasterizerState = {D3D12_FILL_MODE_SOLID, D3D12_CULL_MODE_NONE};
    how.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    how.NumRenderTargets = 1, how.RTVFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM, how.SampleDesc.Count = 1;
    ID3D12PipelineState *pipeline = nullptr;
    need("CreateGraphicsPipelineState", device->CreateGraphicsPipelineState(&how, IID_PPV_ARGS(&pipeline)));

    const float blue[] = {0, 0.25f, 1, 0.5f};
    const D3D12_HEAP_PROPERTIES local = {D3D12_HEAP_TYPE_DEFAULT};
    const D3D12_RESOURCE_DESC desc = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, 64, 48, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D12_TEXTURE_LAYOUT_UNKNOWN, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET};
    const D3D12_CLEAR_VALUE cleared = {DXGI_FORMAT_R8G8B8A8_UNORM, {blue[0], blue[1], blue[2], blue[3]}};
    ID3D12Resource *target = nullptr;
    need("CreateCommittedResource", device->CreateCommittedResource(&local, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RENDER_TARGET, &cleared, IID_PPV_ARGS(&target)));
    const D3D12_DESCRIPTOR_HEAP_DESC one = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
    ID3D12DescriptorHeap *views = nullptr;
    need("CreateDescriptorHeap", device->CreateDescriptorHeap(&one, IID_PPV_ARGS(&views)));
    const D3D12_CPU_DESCRIPTOR_HANDLE view = views->GetCPUDescriptorHandleForHeapStart();
    device->CreateRenderTargetView(target, nullptr, view);

    const D3D12_VIEWPORT all = {0, 0, 64, 48, 0, 1};
    const D3D12_RECT whole = {0, 0, 64, 48};
    queue.list->ClearRenderTargetView(view, blue, 0, nullptr);
    queue.list->OMSetRenderTargets(1, &view, FALSE, nullptr);
    queue.list->RSSetViewports(1, &all);
    queue.list->RSSetScissorRects(1, &whole);
    queue.list->SetGraphicsRootSignature(root);
    queue.list->SetPipelineState(pipeline);
    queue.list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    queue.list->DrawInstanced(3, 1, 0, 0);
    queue.picture("triangle", target, D3D12_RESOURCE_STATE_RENDER_TARGET);
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
