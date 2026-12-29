// Direct3D 11: what draws read: vertices of every kind, indices, instances,
// constants and their windows, textures, buffers, samplers, and what is not there.
// waits: 114, 115
// shader: plain vs_5_0
// shader: whole vs_5_0
// shader: negative vs_5_0
// shader: many vs_5_0
// shader: numbered vs_5_0
// shader: filling vs_5_0
// shader: coloured ps_5_0
// shader: constants ps_5_0
// shader: sampled ps_5_0
// shader: distant ps_5_0
// shader: buffers ps_5_0
#include "scene.h"
#include <shaders.h>

static Start start;

static void formats(Canvas &canvas) {
    // A quad whose corners take 16 bytes of anything as their colour.
    const float at[][2] = {{-0.9f, 0.9f}, {0.9f, 0.9f}, {-0.9f, -0.9f}, {0.9f, -0.9f}};
    UINT bits[4][4];
    Random random = {5};
    for (auto &corner : bits)
        for (auto &word : corner) word = random.next(1u << 31) * 2 + random.next(2);
    const float real[4][4] = {{1, 0, 0, 1}, {0.5f, 1, 0, 0.5f}, {0, 0.25f, 1, 0}, {1, 1, 1, 1}};
    ID3D11Buffer *places = buffer(at, D3D11_BIND_VERTEX_BUFFER), *anything = buffer(bits, D3D11_BIND_VERTEX_BUFFER), *reals = buffer(real, D3D11_BIND_VERTEX_BUFFER);
    ID3D11VertexShader *shaders[] = {vertex(plain), vertex(whole), vertex(negative)};
    const struct { const char *name; DXGI_FORMAT format; int kind; bool real; } all[] = {
        {"rgba32f", DXGI_FORMAT_R32G32B32A32_FLOAT, 0, true}, {"rgb32f", DXGI_FORMAT_R32G32B32_FLOAT, 0, true}, {"r32f", DXGI_FORMAT_R32_FLOAT, 0, true},
        {"rgba16", DXGI_FORMAT_R16G16B16A16_UNORM, 0}, {"rgba16s", DXGI_FORMAT_R16G16B16A16_SNORM, 0}, {"rg16", DXGI_FORMAT_R16G16_UNORM, 0},
        {"rgb10a2", DXGI_FORMAT_R10G10B10A2_UNORM, 0}, {"rgba8", DXGI_FORMAT_R8G8B8A8_UNORM, 0}, {"rgba8s", DXGI_FORMAT_R8G8B8A8_SNORM, 0},
        {"bgra8", DXGI_FORMAT_B8G8R8A8_UNORM, 0}, {"rg8", DXGI_FORMAT_R8G8_UNORM, 0}, {"r8", DXGI_FORMAT_R8_UNORM, 0},
        {"rgba32u", DXGI_FORMAT_R32G32B32A32_UINT, 1}, {"rgba16u", DXGI_FORMAT_R16G16B16A16_UINT, 1}, {"rgba8u", DXGI_FORMAT_R8G8B8A8_UINT, 1}, {"rgb10a2u", DXGI_FORMAT_R10G10B10A2_UINT, 1},
        {"rgba8i", DXGI_FORMAT_R8G8B8A8_SINT, 2}, {"rg8i", DXGI_FORMAT_R8G8_SINT, 2}};
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    for (auto &one : all) {
        const auto how = {D3D11_INPUT_ELEMENT_DESC{"AT", 0, DXGI_FORMAT_R32G32_FLOAT, 0, 0}, D3D11_INPUT_ELEMENT_DESC{"COLOUR", 0, one.format, 1, 0}};
        context->IASetInputLayout(one.kind == 0 ? layout(how, plain) : one.kind == 1 ? layout(how, whole) : layout(how, negative));
        context->VSSetShader(shaders[one.kind], nullptr, 0);
        ID3D11Buffer *bound[] = {places, one.real ? reals : anything};
        const UINT strides[] = {8, 16}, offsets[] = {0, 0};
        context->IASetVertexBuffers(0, 2, bound, strides, offsets);
        canvas.begin();
        context->Draw(4, 0);
        canvas.keep(one.name);
    }
}

struct Vertex {
    float x, y;
    UINT colour;
};

static void indices(Canvas &canvas) {
    Vertex grid[25];
    for (int i = 0; i < 25; i++) grid[i] = {i % 5 * 0.45f - 0.9f, i / 5 * -0.45f + 0.9f, 0xff000000u | (i * 10) << 16 | (255 - i * 9) << 8 | (i * 77 & 255)};
    const USHORT narrow[] = {99, 0, 1, 5, 6, 7, 12, 0xffff, 15, 16, 20, 21, 0xffff, 18, 19, 23, 24, 14, 13, 8};
    UINT wide[20];
    for (int i = 0; i < 20; i++) wide[i] = narrow[i] == 0xffff ? 0xffffffffu : narrow[i];
    ID3D11Buffer *vertices = buffer(grid, D3D11_BIND_VERTEX_BUFFER), *shorts = buffer(narrow, D3D11_BIND_INDEX_BUFFER), *longs = buffer(wide, D3D11_BIND_INDEX_BUFFER);
    context->IASetInputLayout(layout({{"AT", 0, DXGI_FORMAT_R32G32_FLOAT, 0, 0}, {"COLOUR", 0, DXGI_FORMAT_R8G8B8A8_UNORM, 0, 8}}, plain));
    context->VSSetShader(vertex(plain), nullptr, 0);
    UINT stride = 12, offset = 0;
    context->IASetVertexBuffers(0, 1, &vertices, &stride, &offset);
    context->IASetIndexBuffer(shorts, DXGI_FORMAT_R16_UINT, 2);
    canvas.begin(), context->DrawIndexed(19, 0, 0), canvas.keep("strips");
    context->IASetIndexBuffer(longs, DXGI_FORMAT_R32_UINT, 0);
    canvas.begin(), context->DrawIndexed(19, 1, 0), canvas.keep("strips32");
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    canvas.begin(), context->DrawIndexed(6, 2, 7), context->DrawIndexed(3, 13, -8), canvas.keep("bases");
    // More indices than there are, vertices behind the end, and none at all.
    canvas.begin(), context->DrawIndexed(60, 14, 0), context->DrawIndexed(6, 2, 20), canvas.keep("behind");
    context->IASetIndexBuffer(nullptr, DXGI_FORMAT_R16_UINT, 0);
    canvas.begin(), context->DrawIndexed(18, 0, 6), context->Draw(6, 4), canvas.keep("unindexed");
    // Strides of 0 and in between, and an offset.
    stride = 24, offset = 12;
    context->IASetVertexBuffers(0, 1, &vertices, &stride, &offset);
    canvas.begin(), context->Draw(12, 0), canvas.keep("strides");
    stride = 0, offset = 24;
    context->IASetVertexBuffers(0, 1, &vertices, &stride, &offset);
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
    canvas.begin(), context->Draw(3, 0), canvas.keep("stride0");
}

static void instances(Canvas &canvas) {
    const float shape[][2] = {{-1, 1}, {1, 1}, {-1, -1}, {1, -1}};
    float places[16][2];
    UINT colours[16];
    for (int i = 0; i < 16; i++) places[i][0] = i % 4 * 0.5f - 0.75f, places[i][1] = i / 4 * 0.5f - 0.75f, colours[i] = 0xff4080ffu + i * 0x0a1000u - i * 12;
    ID3D11Buffer *bound[] = {buffer(shape, D3D11_BIND_VERTEX_BUFFER), buffer(places, D3D11_BIND_VERTEX_BUFFER), buffer(colours, D3D11_BIND_VERTEX_BUFFER)};
    const UINT strides[] = {8, 8, 4}, offsets[3] = {};
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    context->IASetVertexBuffers(0, 3, bound, strides, offsets);
    context->VSSetShader(vertex(many), nullptr, 0);
    for (UINT rate = 0; rate < 4; rate++) {
        context->IASetInputLayout(layout({{"AT", 0, DXGI_FORMAT_R32G32_FLOAT, 0, 0}, {"TO", 0, DXGI_FORMAT_R32G32_FLOAT, 1, 0, D3D11_INPUT_PER_INSTANCE_DATA, 1}, {"COLOUR", 0, DXGI_FORMAT_R8G8B8A8_UNORM, 2, 0, D3D11_INPUT_PER_INSTANCE_DATA, rate}}, many));
        const char *names[] = {"rate0", "rate1", "rate2", "rate3"};
        canvas.begin(), context->DrawInstanced(4, 9, 0, 3), canvas.keep(names[rate]);
    }
}

static void constants_and_windows(Canvas &canvas) {
    float many[1024][4];
    for (int i = 0; i < 1024; i++) many[i][0] = i % 7 / 6.0f, many[i][1] = i % 11 / 10.0f, many[i][2] = i / 1023.0f, many[i][3] = 1;
    ID3D11Buffer *big = buffer(many, D3D11_BIND_CONSTANT_BUFFER), *few = buffer(32, D3D11_BIND_CONSTANT_BUFFER, many[500]), *none = nullptr;
    ID3D11DeviceContext1 *one = also<ID3D11DeviceContext1>(context);
    context->VSSetShader(vertex(filling), nullptr, 0), context->PSSetShader(pixel(constants), nullptr, 0);
    context->PSSetConstantBuffers(0, 1, &big), context->PSSetConstantBuffers(5, 1, &big);
    canvas.begin(), context->Draw(4, 0), canvas.keep("constants");
    context->PSSetConstantBuffers(0, 1, &none);
    canvas.begin(), context->Draw(4, 0), canvas.keep("unbound");
    context->PSSetConstantBuffers(0, 1, &few), context->PSSetConstantBuffers(5, 1, &few);
    canvas.begin(), context->Draw(4, 0), canvas.keep("short");
    UINT from = 16, count = 16;
    one->PSSetConstantBuffers1(0, 1, &big, &from, &count);
    from = 256, count = 128;
    one->PSSetConstantBuffers1(5, 1, &big, &from, &count);
    canvas.begin(), context->Draw(4, 0), canvas.keep("window");
    from = 960, count = 4096;
    one->PSSetConstantBuffers1(5, 1, &big, &from, &count);
    canvas.begin(), context->Draw(4, 0), canvas.keep("window_behind");
}

static void textures(Canvas &canvas) {
    ID3D11ShaderResourceView *views[4], *none[4] = {};
    for (UINT k = 0; k < 4; k++) {
        UINT texels[64];
        for (UINT i = 0; i < 64; i++) texels[i] = 0xff000000u | ((i ^ i / 8) & 1 ? 0xffffffu >> k * 4 : 0x203040u * (k + 1) + i);
        const D3D11_SUBRESOURCE_DATA data = {texels, 32};
        views[k] = shown(texture(8, 8, {DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_SHADER_RESOURCE}, &data));
    }
    ID3D11SamplerState *how[] = {sampler(D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_TEXTURE_ADDRESS_WRAP), sampler(D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_TEXTURE_ADDRESS_MIRROR),
                                 sampler(D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_TEXTURE_ADDRESS_CLAMP), sampler(D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_TEXTURE_ADDRESS_MIRROR_ONCE)};
    ID3D11SamplerState *linear[] = {sampler(D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_TEXTURE_ADDRESS_BORDER)}, *unset[4] = {};
    context->PSSetShader(pixel(sampled), nullptr, 0);
    context->PSSetShaderResources(0, 4, views), context->PSSetSamplers(0, 4, how);
    canvas.begin(), context->Draw(4, 0), canvas.keep("sampled");
    context->PSSetShaderResources(1, 1, none), context->PSSetShaderResources(2, 1, views), context->PSSetSamplers(2, 1, linear);
    canvas.begin(), context->Draw(4, 0), canvas.keep("other");
    context->PSSetSamplers(0, 4, unset);
    canvas.begin(), context->Draw(4, 0), canvas.keep("unset");
    context->PSSetShader(pixel(distant), nullptr, 0);
    context->PSSetShaderResources(127, 1, views + 3), context->PSSetSamplers(15, 1, linear);
    canvas.begin(), context->Draw(4, 0), canvas.keep("last");

    UINT data[256];
    float real[256][3];
    for (UINT i = 0; i < 256; i++) data[i] = i * 0x01030507u, real[i][0] = i / 255.0f, real[i][1] = 1 - i / 255.0f, ((UINT *)real[i])[2] = i % 64;
    const UINT bind = D3D11_BIND_SHADER_RESOURCE;
    ID3D11Buffer *typed = buffer(data, bind), *raw = buffer(data, bind, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS), *items = buffer(real, bind, D3D11_USAGE_DEFAULT, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, 12);
    const auto a = CD3D11_SHADER_RESOURCE_VIEW_DESC(typed, DXGI_FORMAT_R8G8B8A8_UNORM, 8, 40), b = CD3D11_SHADER_RESOURCE_VIEW_DESC(raw, DXGI_FORMAT_R32_TYPELESS, 16, 50, D3D11_BUFFEREX_SRV_FLAG_RAW), c = CD3D11_SHADER_RESOURCE_VIEW_DESC(items, DXGI_FORMAT_UNKNOWN, 3, 60);
    ID3D11ShaderResourceView *seen[] = {shown(typed, &a), shown(raw, &b), shown(items, &c)};
    context->PSSetShader(pixel(buffers), nullptr, 0), context->PSSetShaderResources(9, 3, seen);
    canvas.begin(), context->Draw(4, 0), canvas.keep("buffers");
    context->PSSetShaderResources(9, 3, none);
    canvas.begin(), context->Draw(4, 0), canvas.keep("no_buffers");
}

int main() {
    Canvas canvas;
    context->RSSetState(raster(D3D11_CULL_NONE));
    context->PSSetShader(pixel(coloured), nullptr, 0);
    formats(canvas);
    indices(canvas);
    instances(canvas);
    context->IASetInputLayout(nullptr), context->VSSetShader(vertex(numbered), nullptr, 0);
    canvas.begin(), context->DrawInstanced(16, 4, 0, 0), canvas.keep("no_layout");
    canvas.begin(), context->DrawInstanced(8, 2, 4, 1), canvas.keep("first");
    context->VSSetShader(nullptr, nullptr, 0);
    canvas.begin(), context->Draw(4, 0), canvas.keep("no_shader");
    // A layout, and no buffer.
    ID3D11Buffer *none[3] = {};
    const UINT zero[3] = {};
    context->IASetVertexBuffers(0, 3, none, zero, zero), context->VSSetShader(vertex(plain), nullptr, 0);
    context->IASetInputLayout(layout({{"AT", 0, DXGI_FORMAT_R32G32_FLOAT, 0, 0}, {"COLOUR", 0, DXGI_FORMAT_R8G8B8A8_UNORM, 0, 8}}, plain));
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_POINTLIST);
    canvas.begin(), context->Draw(4, 0), canvas.keep("no_vertices");
    context->IASetInputLayout(nullptr);
    context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    constants_and_windows(canvas);
    textures(canvas);
    result("GetDeviceRemovedReason", device->GetDeviceRemovedReason());
}
