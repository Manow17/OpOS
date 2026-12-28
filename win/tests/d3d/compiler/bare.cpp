// Reflection of containers that lack parts, or have strange ones.
// waits: 122
// shader: lit ps_5_0
// shader: group cs_5_0
#include "crafted.h"
#include "reflect.h"
#include <shaders.h>

static void about(const char *what, const vector<Part> &parts) {
    const vector<BYTE> all = container(parts);
    ID3D11ShaderReflection *r = nullptr;
    result(what, D3DReflect(all.data(), all.size(), IID_ID3D11ShaderReflection, (void **)&r));
    if (!r) return;
    D3D11_SHADER_DESC d = {};
    HRESULT code = r->GetDesc(&d);
    UINT x = 7, y = 7, z = 7;
    D3D_FEATURE_LEVEL level = {};
    HRESULT found = r->GetMinFeatureLevel(&level);
    const UINT threads = r->GetThreadGroupSize(&x, &y, &z);
    say("  %08lx version %x flags %x buffers %u bound %u in %u out %u patch %u by %d", code, d.Version, d.Flags, d.ConstantBuffers, d.BoundResources, d.InputParameters, d.OutputParameters, d.PatchConstantParameters, d.Creator != nullptr);
    say("  counts %u %u %u %u %u, level %08lx %x, threads %u: %u %u %u, needs %llx", d.InstructionCount, d.TempRegisterCount, d.DclCount, d.FloatInstructionCount, r->GetMovInstructionCount(), found, level, threads, x, y, z, (unsigned long long)r->GetRequiresFlags());
    r->Release();
}

static vector<Part> without(vector<Part> parts, const char *name) {
    for (size_t i = 0; i < parts.size(); i++)
        if (parts[i].name == name) return parts.erase(parts.begin() + i), parts;
    return parts;
}
static vector<BYTE> words(std::initializer_list<unsigned> all) {
    vector<BYTE> bytes;
    for (unsigned w : all) put(bytes, w);
    return bytes;
}
static vector<Part> with(vector<Part> parts, const char *name, vector<BYTE> data) {
    parts = without(parts, name);
    parts.push_back({name, data});
    return parts;
}

int main() {
    char what[64];
    const vector<Part> pixel = parts_of(lit, sizeof lit), compute = parts_of(group, sizeof group);
    for (const auto *own : {&pixel, &compute}) {
        about("whole", *own);
        for (const Part &p : *own) {
            sprintf_s(what, "without %s", p.name.c_str());
            about(what, without(*own, p.name.c_str()));
        }
        about("nothing", {});
    }
    for (int bit = 0; bit < 34; bit++) {
        sprintf_s(what, "needs bit %d", bit);
        about(what, with(pixel, "SFI0", words({bit < 32 ? 1u << bit : 0, bit < 32 ? 0 : 1u << (bit - 32)})));
    }
    about("half of what it needs", with(pixel, "SFI0", words({1})));
    for (unsigned version : {0xffff0200u, 0xffff0201u, 0xffff0202u, 0xffff0300u, 0xfffe0200u}) {
        sprintf_s(what, "Direct3D 9's %x", version);
        about(what, with(pixel, "Aon9", words({12, 12, version})));
    }
    about("nothing for Direct3D 9", with(pixel, "Aon9", {}));
    for (const Part &p : pixel)
        if (p.name == "STAT")
            for (size_t size : {size_t(0), size_t(4), size_t(64), size_t(116), size_t(120), size_t(144), size_t(152), size_t(200)}) {
                Part other = p;
                other.data.resize(size);
                sprintf_s(what, "counts of %zu bytes", size);
                about(what, with(pixel, "STAT", other.data));
            }
    say("== what is wrong");
    vector<BYTE> all(lit, lit + sizeof lit);
    void *r = nullptr;
    const IID &iid = IID_ID3D11ShaderReflection;
    result("nothing", D3DReflect(nullptr, 100, iid, &r));
    result("nowhere", D3DReflect(all.data(), all.size(), iid, nullptr));
    result("nothing, nowhere", D3DReflect(nullptr, 100, iid, nullptr));
    result("too short", D3DReflect(all.data(), all.size() - 1, iid, &r));
    result("three bytes", D3DReflect(all.data(), 3, iid, &r));
    result("another interface", D3DReflect(all.data(), all.size(), IID_IUnknown, &r));
    result("another interface of nothing", D3DReflect(nullptr, 100, IID_IUnknown, &r));
    all.push_back(0);
    result("too long", D3DReflect(all.data(), all.size(), iid, &r));
    all.pop_back(), all[4] ^= 1;
    result("a wrong sum", D3DReflect(all.data(), all.size(), iid, &r));
    result("a wrong sum, nowhere", D3DReflect(all.data(), all.size(), iid, nullptr));
    all[0] = 'X';
    result("another name", D3DReflect(all.data(), all.size(), iid, &r));
}
