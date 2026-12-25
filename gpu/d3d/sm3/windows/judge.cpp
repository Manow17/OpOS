// Runs Direct3D 9 test cases with Microsoft's own implementations, off the
// screen, and prints what they drew: the outside judge of this crate.
//
//   g++ -O1 -w judge.cpp -o judge.exe -static -ld3dcompiler_47 -ldxgi -luuid
//
//   judge run ref|warp|hal < cases > results     draws cases
//   judge asm < sources > words                  assembles (d3dx9_43)
//   judge hlsl PROFILE ENTRY < source > words    compiles one source
//                                                (JUDGE_43=1: d3dcompiler_43)
//   judge dis < words > text                     disassembles (d3dx9_43)
//   judge valid [ref|warp|hal] < words > verdicts
//                                                d3d9's shader validator, or
//                                                a device's CreateXShader
//
// The devices: ref is the reference rasterizer, warp is Direct3D 9 on 12 on
// the software adapter, hal is the PC's GPU. Not every format is on each.
// The GPU is left alone unless JUDGE_CARD is set, which is for people to do.
//
// asm, dis and valid take many shaders, each after a line `case NAME`, and
// answer each with `case NAME` and `words W W ...`, text, `ok` or
// `error ...`. hlsl prints the `words` line alone.
//
// Cases of `run` are text, one statement a line. Numbers are hexadecimal
// without 0x, floats as their bits; those in (parentheses) are decimal.
// What a case does not say is Direct3D's default, but for CULLMODE none,
// ZENABLE false, LIGHTING false. `#` starts a comment line.
//
//   case NAME                      starts a case, everything reset
//   target (W) (H)                 the A32B32G32R32F target, else 8 8
//   clear R G B A                  what it is filled with, else zeros
//   depth                          a depth buffer with stencil, 1.0 and 0
//   vs W ...   ps W ...            shaders, else the fixed function
//   fvf F                          the vertices' format, or line by line:
//   decl STREAM OFFSET TYPE METHOD USAGE INDEX
//   vertices STREAM STRIDE W ...
//   indices I ...                  32 bits each
//   draw PRIMTYPE COUNT            of primitives; draws happen at `end`,
//                                  in order, all with the same state
//   vf|vi|vb REG W ...             vertex shader constants: float4, int4, bool
//   pf|pi|pb REG W ...             pixel shader constants
//   rs STATE VALUE                 render state
//   tss STAGE STATE VALUE          texture stage state
//   ss SAMPLER STATE VALUE         sampler state (vertex samplers: 101 ...)
//   xf WHICH W*16                  transform
//   light INDEX W*26               D3DLIGHT9, enabled too
//   material W*17                  D3DMATERIAL9
//   clip INDEX W*4                 clip plane (enabled by rs)
//   viewport (X) (Y) (W) (H) MINZ MAXZ
//   tex SAMPLER KIND FORMAT (W) (H) (D) (MIPS) W ...
//                                  KIND 2 2D, 3 cube, 4 volume; the mips one
//                                  after the other (a cube: face by face),
//                                  rows packed tight, each mip filled up to
//                                  a whole word
//   end                            draws and prints
//
// Results: `case NAME`, then `error WHAT HRESULT`, or `pixels W H` and a line
// a row with four words a pixel, red first.
#include <windows.h>
#include <d3d9.h>
#include <d3d12.h>
#include <d3dcompiler.h>
#include <dxgi1_4.h>
#include <fcntl.h>
#include <io.h>
#include <stdio.h>
#include <algorithm>
#include <iostream>
#include <map>
#include <set>
#include <string>
#include <vector>

typedef UINT32 u32;
typedef std::vector<u32> Words;

// End tokens after each shader: one cut off is not to be read past its end.
enum { PADDING = 64 };

struct Fail { std::string what; HRESULT code; };

static void need(const char *what, HRESULT code) {
    if (FAILED(code)) throw Fail{what, code};
}

template <class F> static F import(const char *dll, const char *name) {
    F f = (F)GetProcAddress(LoadLibraryA(dll), name);
    if (!f) { fprintf(stderr, "no %s in %s\n", name, dll); exit(1); }
    return f;
}

// ---- Text ---------------------------------------------------------------

struct Line {
    std::string text;
    const char *at;

    bool read() {
        if (!std::getline(std::cin, text)) return false;
        while (!text.empty() && isspace((unsigned char)text.back())) text.pop_back();
        at = text.c_str();
        return true;
    }
    std::string word() {
        while (*at == ' ' || *at == '\t') at++;
        const char *start = at;
        while (*at && *at != ' ' && *at != '\t') at++;
        return std::string(start, at);
    }
    u32 number(int base) {
        char *end;
        u32 value = strtoul(at, &end, base);
        if (end == at || (*end && !isspace((unsigned char)*end))) throw Fail{"number", E_INVALIDARG};
        at = end;
        return value;
    }
    u32 hex() { return number(16); }
    u32 dec() { return number(10); }
    // The words up to the end of the line, at least `least` and a multiple of `unit`.
    Words rest(size_t least = 1, size_t unit = 1) {
        Words words;
        while (*at) words.push_back(hex());
        if (words.size() < least || words.size() % unit) throw Fail{"count", E_INVALIDARG};
        return words;
    }
};

static void put(std::string &out, u32 word) {
    for (int shift = 28; shift >= 0; shift -= 4) out += "0123456789abcdef"[word >> shift & 15];
}

static void print(const std::string &text) {
    fwrite(text.data(), 1, text.size(), stdout);
    fflush(stdout);
}

static std::string words_line(ID3DBlob *code) {
    std::string out = "words";
    const u32 *words = (const u32 *)code->GetBufferPointer();
    for (size_t i = 0; i < code->GetBufferSize() / 4; i++) out += ' ', put(out, words[i]);
    return out + "\n";
}

static std::string one_line(std::string text) {
    std::replace(text.begin(), text.end(), '\n', ' ');
    text.erase(std::remove(text.begin(), text.end(), '\r'), text.end());
    text.erase(std::remove(text.begin(), text.end(), '\0'), text.end());
    while (!text.empty() && text.back() == ' ') text.pop_back();
    return text;
}

static std::string error_line(HRESULT code, const std::string &message = "") {
    std::string out = "error ";
    put(out, code);
    return out + (message.empty() ? "" : " " + one_line(message)) + "\n";
}

static std::string first_line(ID3DBlob *text, HRESULT code) {
    if (!text) return error_line(code);
    std::string line((const char *)text->GetBufferPointer(), text->GetBufferSize());
    line.resize(std::min(line.find('\n'), line.size()));
    // It starts with a made-up file in the current folder, which is nobody's business.
    size_t folder = line.substr(0, line.find(": ")).rfind('\\');
    return "error " + one_line(line.substr(folder == std::string::npos ? 0 : folder + 1)) + "\n";
}

// Hands the text after each `case NAME` to `answer`, prints what it returns.
template <class F> static void each_case(F answer) {
    Line line;
    std::string name, body;
    bool open = false;
    auto close = [&] { if (open) print("case " + name + "\n" + answer(body)); };
    while (line.read()) {
        if (line.word() == "case") {
            close();
            name = line.word(), body.clear(), open = true;
        } else body += line.text + "\n";
    }
    close();
}

// The same for shaders: the words of the `words` line.
template <class F> static void each_shader(F answer) {
    each_case([&](const std::string &body) -> std::string {
        Line line;
        line.text = body, line.at = line.text.c_str();
        while (line.text.back() == '\n') line.text.pop_back();
        try {
            if (line.word() != "words") throw Fail{"words", E_INVALIDARG};
            Words words = line.rest();
            size_t size = words.size();
            words.insert(words.end(), PADDING, D3DSIO_END);
            return answer(words, size);
        } catch (Fail &fail) { return error_line(fail.code, fail.what); }
    });
}

// ---- The device ---------------------------------------------------------

struct Target {
    IDirect3DSurface9 *drawn, *read; // the same one where a target can be locked
    IDirect3DSurface9 *depth;
};

static IDirect3DDevice9 *device;
static IDirect3DStateBlock9 *defaults;
static std::map<std::pair<u32, u32>, Target> targets;

// Direct3D 9 takes a Direct3D 12 device only if its adapter is the one it draws
// on, and else quietly uses the GPU. The software adapter is never that one, so
// this process's device object says it is: a copy of its method table, with
// another GetAdapterLuid.
static LUID display;

static LUID *WINAPI display_luid(ID3D12Device *, LUID *luid) { return *luid = display, luid; }

static void pose_as_display(ID3D12Device *device12, IDXGIFactory4 *factory) {
    enum { GET_ADAPTER_LUID = 43, METHODS = 128 };
    static void *methods[METHODS];
    IDXGIAdapter *adapter;
    DXGI_ADAPTER_DESC about;
    need("display", factory->EnumAdapters(0, &adapter));
    need("display", adapter->GetDesc(&about));
    display = about.AdapterLuid;
    memcpy(methods, *(void ***)device12, sizeof methods);
    methods[GET_ADAPTER_LUID] = (void *)display_luid;
    *(void ***)device12 = methods;
}

static IDirect3D9 *direct3d_on_warp() {
    struct Args { BOOL enable; IUnknown *device, *queues[2]; UINT queue_count, node_mask; };
    IDXGIFactory4 *factory;
    IDXGIAdapter *adapter;
    ID3D12Device *device12;
    need("dxgi", CreateDXGIFactory1(__uuidof(IDXGIFactory4), (void **)&factory));
    need("warp", factory->EnumWarpAdapter(__uuidof(IDXGIAdapter), (void **)&adapter));
    need("d3d12", import<PFN_D3D12_CREATE_DEVICE>("d3d12.dll", "D3D12CreateDevice")(
        adapter, D3D_FEATURE_LEVEL_11_0, __uuidof(ID3D12Device), (void **)&device12));
    pose_as_display(device12, factory);
    Args args = {TRUE, device12};
    return import<IDirect3D9 *(WINAPI *)(UINT, Args *, UINT)>("d3d9.dll", "Direct3DCreate9On12")(
        D3D_SDK_VERSION, &args, 1);
}

static void open_device(const std::string &kind) {
    if (kind != "ref" && kind != "warp" && kind != "hal") throw Fail{"device " + kind, E_INVALIDARG};
    if (kind == "hal" && !getenv("JUDGE_CARD")) throw Fail{"the GPU is asked only with JUDGE_CARD set:", E_ACCESSDENIED};
    IDirect3D9 *d3d = kind == "warp" ? direct3d_on_warp()
        : import<IDirect3D9 *(WINAPI *)(UINT)>("d3d9.dll", "Direct3DCreate9")(D3D_SDK_VERSION);
    if (!d3d) throw Fail{"direct3d", E_FAIL};
    // Direct3D 9 wants a window; this one is never shown.
    WNDCLASSA type = {};
    type.lpfnWndProc = DefWindowProcA, type.lpszClassName = "judge";
    RegisterClassA(&type);
    D3DPRESENT_PARAMETERS present = {};
    present.BackBufferWidth = present.BackBufferHeight = 16;
    present.Windowed = TRUE;
    present.SwapEffect = D3DSWAPEFFECT_DISCARD;
    present.hDeviceWindow = CreateWindowExA(0, "judge", "", WS_POPUP, 0, 0, 16, 16, 0, 0, 0, 0);
    // Hardware vertex processing works on ref too, and there it is another vertex
    // shader than the software one: their `log` differs in the last bit.
    need("device", d3d->CreateDevice(0, kind == "ref" ? D3DDEVTYPE_REF : D3DDEVTYPE_HAL, present.hDeviceWindow,
        D3DCREATE_HARDWARE_VERTEXPROCESSING | D3DCREATE_FPU_PRESERVE, &present, &device));
    if (kind == "warp" && !GetModuleHandleA("d3d9on12.dll")) throw Fail{"warp: this is the GPU", E_FAIL};
    device->SetRenderState(D3DRS_CULLMODE, D3DCULL_NONE);
    device->SetRenderState(D3DRS_ZENABLE, FALSE);
    device->SetRenderState(D3DRS_LIGHTING, FALSE);
    // Not all devices begin with zeros here.
    static const float zeros[256][4] = {};
    device->SetVertexShaderConstantF(0, zeros[0], 256), device->SetPixelShaderConstantF(0, zeros[0], 224);
    need("defaults", device->CreateStateBlock(D3DSBT_ALL, &defaults));
}

static Target &target_of(u32 width, u32 height) {
    Target &target = targets[{width, height}];
    if (target.drawn) return target;
    const D3DFORMAT format = D3DFMT_A32B32G32R32F;
    // The reference has no GetRenderTargetData for this format, but it can lock.
    if (SUCCEEDED(device->CreateOffscreenPlainSurface(width, height, format, D3DPOOL_SYSTEMMEM, &target.read, 0)))
        need("target", device->CreateRenderTarget(width, height, format, D3DMULTISAMPLE_NONE, 0, FALSE, &target.drawn, 0));
    else {
        need("target", device->CreateRenderTarget(width, height, format, D3DMULTISAMPLE_NONE, 0, TRUE, &target.drawn, 0));
        target.read = target.drawn;
    }
    return target;
}

// On warp and hal the first draw with a vertex shader after one without ignores
// the clip planes, in whatever order the state was set. This is that draw: a
// point far off the target.
static void forget_fixed_vertices() {
    static const DWORD pass_through[] = { // vs_1_1, dcl_position v0, mov oPos, v0
        0xfffe0101, 0x0000001f, 0x80000000, 0x900f0000, 0x00000001, 0xc00f0000, 0x90e40000, 0x0000ffff};
    static IDirect3DVertexShader9 *shader;
    if (!shader) need("reset", device->CreateVertexShader(pass_through, &shader));
    const float point[] = {9, 9, 0, 1};
    device->SetVertexShader(shader);
    device->SetFVF(D3DFVF_XYZW);
    device->BeginScene();
    device->DrawPrimitiveUP(D3DPT_POINTLIST, 1, point, sizeof point);
    device->EndScene();
}

// ---- A case -------------------------------------------------------------

struct Case {
    std::string name;
    u32 width = 8, height = 8;
    Words clear = {0, 0, 0, 0};
    bool depth = false, has_viewport = false, shaded = false;
    D3DVIEWPORT9 viewport;
    std::vector<D3DVERTEXELEMENT9> elements;
    Words indices;
    u32 vertices = ~0u; // how many the shortest stream has
    std::vector<std::pair<u32, u32>> draws;
    std::set<u32> lights, transforms;
    std::vector<IUnknown *> objects;

    template <class T> T *keep(T *object) { return objects.push_back(object), object; }

    ~Case() {
        // The state block knows neither lights nor world matrices made after it.
        for (u32 light : lights) device->LightEnable(light, FALSE);
        const D3DMATRIX one = {1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1};
        for (u32 transform : transforms) device->SetTransform((D3DTRANSFORMSTATETYPE)transform, &one);
        defaults->Apply();
        if (!shaded) forget_fixed_vertices();
        for (u32 i = 0; i < 16; i++) device->SetTexture(i, 0), device->SetStreamSource(i, 0, 0, 0);
        for (u32 i = 0; i < 4; i++) device->SetTexture(D3DVERTEXTEXTURESAMPLER0 + i, 0);
        device->SetVertexShader(0), device->SetPixelShader(0), device->SetIndices(0);
        device->SetVertexDeclaration(0);
        for (IUnknown *object : objects) object->Release();
    }

    void statement(const std::string &verb, Line &line);
    void texture(Line &line);
    std::string draw();
};

// How a format's rows are packed: blocks of `side` texels squared.
struct Packing { u32 bytes, side; };

static Packing packing(u32 format) {
    switch (format) {
    case D3DFMT_DXT1: return {8, 4};
    case D3DFMT_DXT2: case D3DFMT_DXT3: case D3DFMT_DXT4: case D3DFMT_DXT5: return {16, 4};
    case D3DFMT_A32B32G32R32F: return {16, 1};
    case D3DFMT_A16B16G16R16: case D3DFMT_Q16W16V16U16: case D3DFMT_A16B16G16R16F: case D3DFMT_G32R32F: return {8, 1};
    case D3DFMT_R5G6B5: case D3DFMT_X1R5G5B5: case D3DFMT_A1R5G5B5: case D3DFMT_A4R4G4B4: case D3DFMT_A8R3G3B2:
    case D3DFMT_X4R4G4B4: case D3DFMT_A8P8: case D3DFMT_A8L8: case D3DFMT_V8U8: case D3DFMT_L6V5U5: case D3DFMT_L16:
    case D3DFMT_R16F: case D3DFMT_CxV8U8: return {2, 1};
    case D3DFMT_R3G3B2: case D3DFMT_A8: case D3DFMT_P8: case D3DFMT_L8: case D3DFMT_A4L4: return {1, 1};
    default: return {4, 1};
    }
}

void Case::texture(Line &line) {
    u32 sampler = line.hex(), kind = line.hex(), format = line.hex();
    u32 width = line.dec(), height = line.dec(), depth = line.dec(), mips = line.dec();
    Words data = line.rest(0);
    if (kind < 2 || kind > 4 || !width || !height || !depth || !mips) throw Fail{"tex", E_INVALIDARG};

    auto create = [&](D3DPOOL pool, IDirect3DBaseTexture9 **made) {
        D3DFORMAT f = (D3DFORMAT)format;
        return kind == 2 ? device->CreateTexture(width, height, mips, 0, f, pool, (IDirect3DTexture9 **)made, 0)
            : kind == 3 ? device->CreateCubeTexture(width, mips, 0, f, pool, (IDirect3DCubeTexture9 **)made, 0)
            : device->CreateVolumeTexture(width, height, depth, mips, 0, f, pool, (IDirect3DVolumeTexture9 **)made, 0);
    };
    // Where the managed pool does not do, through a copy in system memory.
    IDirect3DBaseTexture9 *used = 0, *filled = 0;
    if (SUCCEEDED(create(D3DPOOL_MANAGED, &used))) filled = keep(used);
    else {
        need("tex", create(D3DPOOL_DEFAULT, &used)), keep(used);
        need("tex", create(D3DPOOL_SYSTEMMEM, &filled)), keep(filled);
    }

    const Packing pack = packing(format);
    size_t at = 0;
    for (u32 face = 0; face < (kind == 3 ? 6 : 1); face++) for (u32 mip = 0; mip < mips; mip++) {
        u32 row = (std::max(width >> mip, 1u) + pack.side - 1) / pack.side * pack.bytes;
        u32 rows = (std::max(height >> mip, 1u) + pack.side - 1) / pack.side;
        u32 slices = kind == 4 ? std::max(depth >> mip, 1u) : 1;
        size_t size = ((size_t)row * rows * slices + 3) / 4;
        if (data.size() - at < size) throw Fail{"tex", E_INVALIDARG};
        const char *from = (const char *)&data[at];
        at += size;

        auto *flat = (IDirect3DTexture9 *)filled;
        auto *cube = (IDirect3DCubeTexture9 *)filled;
        auto *volume = (IDirect3DVolumeTexture9 *)filled;
        D3DLOCKED_RECT rect;
        D3DLOCKED_BOX box = {};
        if (kind == 4) need("tex", volume->LockBox(mip, &box, 0, 0));
        else {
            need("tex", kind == 2 ? flat->LockRect(mip, &rect, 0, 0) : cube->LockRect((D3DCUBEMAP_FACES)face, mip, &rect, 0, 0));
            box.pBits = rect.pBits, box.RowPitch = rect.Pitch;
        }
        for (u32 z = 0; z < slices; z++) for (u32 y = 0; y < rows; y++, from += row)
            memcpy((char *)box.pBits + (size_t)z * box.SlicePitch + (size_t)y * box.RowPitch, from, row);
        if (kind == 4) volume->UnlockBox(mip);
        else if (kind == 2) flat->UnlockRect(mip);
        else cube->UnlockRect((D3DCUBEMAP_FACES)face, mip);
    }
    if (at != data.size()) throw Fail{"tex", E_INVALIDARG};
    if (filled != used) need("tex", device->UpdateTexture(filled, used));
    need("tex", device->SetTexture(sampler, used));
}

void Case::statement(const std::string &verb, Line &line) {
    const char *what = verb.c_str();
    if (verb == "target") width = line.dec(), height = line.dec();
    else if (verb == "clear") clear = line.rest(4, 4);
    else if (verb == "depth") depth = true;
    else if (verb == "vs" || verb == "ps") {
        Words words = line.rest();
        words.insert(words.end(), PADDING, D3DSIO_END);
        if (verb == "vs") {
            IDirect3DVertexShader9 *shader;
            need(what, device->CreateVertexShader((DWORD *)words.data(), &shader));
            need(what, device->SetVertexShader(keep(shader)));
            shaded = true;
        } else {
            IDirect3DPixelShader9 *shader;
            need(what, device->CreatePixelShader((DWORD *)words.data(), &shader));
            need(what, device->SetPixelShader(keep(shader)));
        }
    } else if (verb == "fvf") need(what, device->SetFVF(line.hex()));
    else if (verb == "decl") {
        Words w = line.rest(6, 6);
        elements.push_back({(WORD)w[0], (WORD)w[1], (BYTE)w[2], (BYTE)w[3], (BYTE)w[4], (BYTE)w[5]});
    } else if (verb == "vertices") {
        u32 stream = line.hex(), stride = line.hex();
        Words data = line.rest();
        if (stride) vertices = std::min(vertices, u32(data.size() * 4 / stride));
        data.insert(data.end(), 16, 0); // an element may reach past the last stride
        IDirect3DVertexBuffer9 *buffer;
        void *to;
        need(what, device->CreateVertexBuffer(data.size() * 4, D3DUSAGE_WRITEONLY, 0, D3DPOOL_DEFAULT, &buffer, 0));
        keep(buffer);
        need(what, buffer->Lock(0, 0, &to, 0));
        memcpy(to, data.data(), data.size() * 4);
        buffer->Unlock();
        need(what, device->SetStreamSource(stream, buffer, 0, stride));
    } else if (verb == "indices") {
        indices = line.rest();
        IDirect3DIndexBuffer9 *buffer;
        void *to;
        need(what, device->CreateIndexBuffer(indices.size() * 4, D3DUSAGE_WRITEONLY, D3DFMT_INDEX32, D3DPOOL_DEFAULT, &buffer, 0));
        keep(buffer);
        need(what, buffer->Lock(0, 0, &to, 0));
        memcpy(to, indices.data(), indices.size() * 4);
        buffer->Unlock();
        need(what, device->SetIndices(buffer));
    } else if (verb == "draw") {
        u32 type = line.hex();
        draws.push_back({type, line.hex()});
    } else if (verb == "vf" || verb == "pf") {
        u32 reg = line.hex();
        Words w = line.rest(4, 4);
        need(what, verb == "vf" ? device->SetVertexShaderConstantF(reg, (float *)w.data(), w.size() / 4)
            : device->SetPixelShaderConstantF(reg, (float *)w.data(), w.size() / 4));
    } else if (verb == "vi" || verb == "pi") {
        u32 reg = line.hex();
        Words w = line.rest(4, 4);
        need(what, verb == "vi" ? device->SetVertexShaderConstantI(reg, (int *)w.data(), w.size() / 4)
            : device->SetPixelShaderConstantI(reg, (int *)w.data(), w.size() / 4));
    } else if (verb == "vb" || verb == "pb") {
        u32 reg = line.hex();
        Words w = line.rest();
        need(what, verb == "vb" ? device->SetVertexShaderConstantB(reg, (BOOL *)w.data(), w.size())
            : device->SetPixelShaderConstantB(reg, (BOOL *)w.data(), w.size()));
    } else if (verb == "rs") {
        u32 state = line.hex();
        need(what, device->SetRenderState((D3DRENDERSTATETYPE)state, line.hex()));
    } else if (verb == "tss") {
        u32 stage = line.hex(), state = line.hex();
        need(what, device->SetTextureStageState(stage, (D3DTEXTURESTAGESTATETYPE)state, line.hex()));
    } else if (verb == "ss") {
        u32 sampler = line.hex(), state = line.hex();
        need(what, device->SetSamplerState(sampler, (D3DSAMPLERSTATETYPE)state, line.hex()));
    } else if (verb == "xf") {
        u32 which = line.hex();
        need(what, device->SetTransform((D3DTRANSFORMSTATETYPE)which, (D3DMATRIX *)line.rest(16, 16).data()));
        transforms.insert(which);
    } else if (verb == "light") {
        u32 index = line.hex();
        need(what, device->SetLight(index, (D3DLIGHT9 *)line.rest(26, 26).data()));
        need(what, device->LightEnable(index, TRUE));
        lights.insert(index);
    } else if (verb == "material") need(what, device->SetMaterial((D3DMATERIAL9 *)line.rest(17, 17).data()));
    else if (verb == "clip") {
        u32 index = line.hex();
        need(what, device->SetClipPlane(index, (float *)line.rest(4, 4).data()));
    } else if (verb == "viewport") {
        viewport.X = line.dec(), viewport.Y = line.dec();
        viewport.Width = line.dec(), viewport.Height = line.dec();
        memcpy(&viewport.MinZ, line.rest(2, 2).data(), 8);
        has_viewport = true;
    } else if (verb == "tex") texture(line);
    else throw Fail{"statement", E_INVALIDARG};
}

static u32 corners(u32 type, u32 count) {
    switch (type) {
    case D3DPT_POINTLIST: return count;
    case D3DPT_LINELIST: return count * 2;
    case D3DPT_LINESTRIP: return count + 1;
    case D3DPT_TRIANGLELIST: return count * 3;
    default: return count + 2;
    }
}

std::string Case::draw() {
    Target &target = target_of(width, height);
    D3DLOCKED_RECT rect;
    need("clear", target.read->LockRect(&rect, 0, 0));
    for (u32 y = 0; y < height; y++) for (u32 x = 0; x < width; x++)
        memcpy((char *)rect.pBits + y * rect.Pitch + x * 16, clear.data(), 16);
    target.read->UnlockRect();
    if (target.read != target.drawn) need("clear", device->UpdateSurface(target.read, 0, target.drawn, 0));

    need("target", device->SetRenderTarget(0, target.drawn)); // sets the viewport too
    if (depth && !target.depth)
        need("depth", device->CreateDepthStencilSurface(width, height, D3DFMT_D24S8, D3DMULTISAMPLE_NONE, 0, FALSE, &target.depth, 0));
    need("depth", device->SetDepthStencilSurface(depth ? target.depth : 0));
    if (depth) need("depth", device->Clear(0, 0, D3DCLEAR_ZBUFFER | D3DCLEAR_STENCIL, 0, 1, 0));
    if (has_viewport) need("viewport", device->SetViewport(&viewport));
    if (!elements.empty()) {
        elements.push_back(D3DDECL_END());
        IDirect3DVertexDeclaration9 *declaration;
        need("decl", device->CreateVertexDeclaration(elements.data(), &declaration));
        need("decl", device->SetVertexDeclaration(keep(declaration)));
    }

    u32 have = indices.empty() ? vertices : indices.size();
    if (vertices == ~0u) throw Fail{"vertices", E_INVALIDARG};
    for (u32 index : indices) if (index >= vertices) throw Fail{"indices", E_INVALIDARG};
    need("draw", device->BeginScene());
    HRESULT code = S_OK;
    for (auto &[type, count] : draws) {
        if (SUCCEEDED(code)) code = corners(type, count) > have ? E_INVALIDARG
            : indices.empty() ? device->DrawPrimitive((D3DPRIMITIVETYPE)type, 0, count)
            : device->DrawIndexedPrimitive((D3DPRIMITIVETYPE)type, 0, 0, vertices, 0, count);
    }
    HRESULT ended = device->EndScene();
    need("draw", code), need("draw", ended);

    if (target.read != target.drawn) need("read", device->GetRenderTargetData(target.drawn, target.read));
    need("read", target.read->LockRect(&rect, 0, D3DLOCK_READONLY));
    std::string out = "pixels " + std::to_string(width) + " " + std::to_string(height) + "\n";
    for (u32 y = 0; y < height; y++) {
        const u32 *row = (const u32 *)((char *)rect.pBits + y * rect.Pitch);
        for (u32 i = 0; i < width * 4; i++) put(out, row[i]), out += i + 1 < width * 4 ? ' ' : '\n';
    }
    target.read->UnlockRect();
    return out;
}

static void run() {
    Line line;
    Case *open = 0; // the case that takes statements: none after an error or `end`
    auto close = [&](const std::string &result) {
        print("case " + open->name + "\n" + result);
        delete open;
        open = 0;
    };
    auto failed = [&](const Fail &fail) {
        std::string out = "error " + fail.what + " ";
        put(out, fail.code);
        close(out + "\n");
        if (FAILED(device->TestCooperativeLevel())) { fprintf(stderr, "the device is lost\n"); exit(1); }
    };
    while (line.read()) {
        std::string verb = line.word();
        if (verb == "case") {
            if (open) failed({"end", E_INVALIDARG});
            open = new Case;
            open->name = line.word();
        } else if (open && !verb.empty() && verb[0] != '#') try {
            if (verb == "end") close(open->draw());
            else open->statement(verb, line);
        } catch (Fail &fail) { failed(fail); }
    }
    if (open) failed({"end", E_INVALIDARG});
}

// ---- Shaders alone ------------------------------------------------------

static void assemble() {
    auto assembler = import<HRESULT(WINAPI *)(const char *, UINT, const void *, void *, DWORD, ID3DBlob **, ID3DBlob **)>(
        "d3dx9_43.dll", "D3DXAssembleShader");
    each_case([&](const std::string &source) {
        ID3DBlob *code = 0, *errors = 0;
        HRESULT result = assembler(source.data(), source.size(), 0, 0, 0, &code, &errors);
        std::string out = SUCCEEDED(result) ? words_line(code) : first_line(errors, result);
        if (code) code->Release();
        if (errors) errors->Release();
        return out;
    });
}

static void disassemble() {
    auto disassembler = import<HRESULT(WINAPI *)(const u32 *, BOOL, const char *, ID3DBlob **)>(
        "d3dx9_43.dll", "D3DXDisassembleShader");
    each_shader([&](const Words &words, size_t) {
        ID3DBlob *text = 0;
        HRESULT result = disassembler(words.data(), FALSE, 0, &text);
        if (FAILED(result)) return error_line(result);
        std::string out((const char *)text->GetBufferPointer());
        text->Release();
        return out;
    });
}

static bool compile(const char *profile, const char *entry) {
    std::string source{std::istreambuf_iterator<char>(std::cin), {}};
    ID3DBlob *code = 0, *errors = 0;
    HRESULT result = import<pD3DCompile>(getenv("JUDGE_43") ? "d3dcompiler_43.dll" : "d3dcompiler_47.dll", "D3DCompile")(
        source.data(), source.size(), 0, 0, 0, entry, profile, 0, 0, &code, &errors);
    print(SUCCEEDED(result) ? words_line(code) : first_line(errors, result));
    return SUCCEEDED(result);
}

// The words of the instruction at `at`.
static u32 length(const u32 *at, u32 version) {
    u32 opcode = *at & D3DSI_OPCODE_MASK;
    if (opcode == D3DSIO_COMMENT) return 1 + ((*at & D3DSI_COMMENTSIZE_MASK) >> D3DSI_COMMENTSIZE_SHIFT);
    if (opcode == D3DSIO_END) return 1;
    if (D3DSHADER_VERSION_MAJOR(version) >= 2) return 1 + ((*at & D3DSI_INSTLENGTH_MASK) >> D3DSI_INSTLENGTH_SHIFT);
    // Before 2.0 only the operands' top bit tells, and a def's floats have none.
    if (opcode == D3DSIO_DEF) return 6;
    u32 words = 1;
    while (at[words] >> 31) words++;
    return words;
}

// d3d9.dll's validator, as measured: Begin, an Instruction for the version, for
// each instruction and for the end token, then End, which gives the verdict.
// Messages come as they are found; severity 2 is an instruction's error, 6 the
// whole shader's.
typedef HRESULT(WINAPI *Message)(const char *file, UINT line, DWORD_PTR severity, DWORD_PTR number, const char *text, void *user);

struct Validator : IUnknown {
    virtual HRESULT WINAPI Begin(Message message, void *user, DWORD_PTR reserved) = 0;
    virtual HRESULT WINAPI Instruction(const char *file, UINT line, const u32 *words, UINT count) = 0;
    virtual HRESULT WINAPI End() = 0;
};

static HRESULT WINAPI first_message(const char *, UINT, DWORD_PTR, DWORD_PTR, const char *text, void *user) {
    std::string &first = *(std::string *)user;
    if (first.empty() && text) first = text;
    return S_OK;
}

static void validate() {
    auto create = import<Validator *(WINAPI *)()>("d3d9.dll", "Direct3DShaderValidatorCreate9");
    each_shader([&](const Words &words, size_t size) {
        Validator *validator = create();
        std::string message;
        HRESULT code = validator->Begin(first_message, &message, 0);
        size_t at = 0, count = 1;
        bool ended = false;
        while (SUCCEEDED(code) && !ended && at < size) {
            code = validator->Instruction(0, at, &words[at], count);
            ended = at && words[at] == D3DSIO_END;
            at += count;
            if (at < size) count = length(&words[at], words[0]);
            if (at + count > words.size()) break;
        }
        if (SUCCEEDED(code)) code = validator->End();
        validator->Release();
        if (SUCCEEDED(code) && !ended) code = E_INVALIDARG, message = "no end";
        return FAILED(code) ? error_line(code, message) : std::string("ok\n");
    });
}

static void create_shaders() {
    each_shader([&](const Words &words, size_t) {
        IDirect3DVertexShader9 *vertex = 0;
        IDirect3DPixelShader9 *pixel = 0;
        HRESULT code = words[0] >> 16 == 0xfffe ? device->CreateVertexShader((DWORD *)words.data(), &vertex)
            : device->CreatePixelShader((DWORD *)words.data(), &pixel);
        if (vertex) vertex->Release();
        if (pixel) pixel->Release();
        return FAILED(code) ? error_line(code) : std::string("ok\n");
    });
}

int main(int argc, char **argv) try {
    _setmode(_fileno(stdout), _O_BINARY);
    std::ios::sync_with_stdio(false);
    std::string verb = argc > 1 ? argv[1] : "";
    if (verb == "run" && argc == 3) open_device(argv[2]), run();
    else if (verb == "asm" && argc == 2) assemble();
    else if (verb == "dis" && argc == 2) disassemble();
    else if (verb == "valid" && argc == 2) validate();
    else if (verb == "valid" && argc == 3) open_device(argv[2]), create_shaders();
    else if (verb == "hlsl" && argc == 4) return !compile(argv[2], argv[3]);
    else {
        fprintf(stderr, "judge run ref|warp|hal, asm, dis, hlsl PROFILE ENTRY, valid [ref|warp|hal]\n");
        return 2;
    }
    fflush(stdout);
    _exit(0); // the driver's own clearing up is slow, and none of it matters
} catch (Fail &fail) {
    fprintf(stderr, "error %s %08lx\n", fail.what.c_str(), fail.code);
    return 1;
}
