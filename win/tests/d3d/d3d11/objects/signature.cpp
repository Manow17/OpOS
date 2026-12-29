// Direct3D 11: an input layout against a signature alone, without its shader.
// waits: 114, 122
// shader: vertex vs_4_0
#include "grid.h"
#include <d3dcompiler.h>
#include <shaders.h>
#pragma comment(lib, "d3dcompiler.lib")

int main() {
    ID3D11DeviceContext *context = nullptr;
    ID3D11Device *device = judge::eleven(&context);
    ID3DBlob *blob = nullptr;
    need("D3DGetInputSignatureBlob", D3DGetInputSignatureBlob(vertex, sizeof vertex, &blob));
    const D3D11_INPUT_ELEMENT_DESC e[] = {
        {"POSITION", 0, DXGI_FORMAT_R32G32B32_FLOAT, 0, 0, D3D11_INPUT_PER_VERTEX_DATA, 0},
        {"MORE", 0, DXGI_FORMAT_R32_FLOAT, 0, 12, D3D11_INPUT_PER_VERTEX_DATA, 0},
    };
    result("a layout", device->CreateInputLayout(e, 2, blob->GetBufferPointer(), blob->GetBufferSize(), nullptr));
    result("without its element", device->CreateInputLayout(e + 1, 1, blob->GetBufferPointer(), blob->GetBufferSize(), nullptr));
    result("as a shader", device->CreateVertexShader(blob->GetBufferPointer(), blob->GetBufferSize(), nullptr, nullptr));
    blob->Release(), context->Release(), device->Release();
}
