// Says what Windows's compiler knows about shaders besides their code: signatures,
// bound resources, constant buffers, groups; or, if one does not compile, what it says.
// OpOS's own compiler has to come to the same.
//
//   g++ -O1 -Wall -static -o facts.exe facts.cpp -ld3dcompiler
//   facts.exe [-m] [-I <folder of world.hlsl>] <file.hlsl>... > facts.txt
//
// With -m it prints only what the compiler says to its user, and "compiles" or the error.
//
// The first lines of a file, comments, say what it is compiled for:
//   // profile ps_4_0 ps_5_0     the profiles; or, as the judge has it: // stage ps, // models 4_0 5_0
//   // entry other               else main
//   // flags 8                   D3DCOMPILE_*, in hex; else 0
// win/tests/d3d/hlsl/README.md says what the output means.
#include <windows.h>
#include <d3d12shader.h>
#include <d3dcompiler.h>

#include <cstdint>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <map>
#include <sstream>
#include <string>
#include <vector>

using std::string;
using std::vector;

static vector<string> folders; // where #include looks
static bool messages = false;  // nothing but messages

static bool load(const string &path, string &text) {
    std::ifstream f(path, std::ios::binary);
    std::stringstream all;
    all << f.rdbuf();
    text = all.str();
    return bool(f);
}

struct Include : ID3DInclude {
    HRESULT __stdcall Open(D3D_INCLUDE_TYPE, LPCSTR name, LPCVOID, LPCVOID *data, UINT *size) override {
        for (const string &folder : folders) {
            string text;
            if (!load(folder + "/" + name, text)) continue;
            char *copy = new char[text.size() + 1];
            memcpy(copy, text.data(), text.size());
            *data = copy;
            *size = UINT(text.size());
            return S_OK;
        }
        return E_FAIL;
    }
    HRESULT __stdcall Close(LPCVOID data) override {
        delete[] static_cast<const char *>(data);
        return S_OK;
    }
};

// The compiler puts the current folder in front of a file's name: away with it.
static string bare(string text) {
    char here[MAX_PATH];
    GetCurrentDirectoryA(sizeof here, here);
    string folder = string(here) + "\\";
    for (size_t at; (at = text.find(folder)) != string::npos;) text.erase(at, folder.size());
    return text;
}

static void print(const char *kind, const D3D12_SIGNATURE_PARAMETER_DESC &p) {
    printf("%s %s %u r%d m%u rw%u sv%d t%d s%u p%d\n", kind, p.SemanticName, p.SemanticIndex, int(p.Register), p.Mask, p.ReadWriteMask, p.SystemValueType, p.ComponentType, p.Stream, p.MinPrecision);
}

static void print_type(ID3D12ShaderReflectionType *type, const char *name, int depth) {
    D3D12_SHADER_TYPE_DESC d;
    if (FAILED(type->GetDesc(&d))) return;
    printf("%*s%s: +%u class %d type %d %ux%u [%u] members %u \"%s\"\n", depth * 2, "", name, d.Offset, d.Class, d.Type, d.Rows, d.Columns, d.Elements, d.Members, d.Name ? d.Name : "");
    for (UINT i = 0; i < d.Members; i++) print_type(type->GetMemberTypeByIndex(i), type->GetMemberTypeName(i), depth + 1);
}

static void print_buffer(ID3D12ShaderReflectionConstantBuffer *b) {
    D3D12_SHADER_BUFFER_DESC d;
    if (FAILED(b->GetDesc(&d))) return;
    printf("buffer %s type %d size %u flags %u variables %u\n", d.Name, d.Type, d.Size, d.uFlags, d.Variables);
    for (UINT i = 0; i < d.Variables; i++) {
        ID3D12ShaderReflectionVariable *v = b->GetVariableByIndex(i);
        D3D12_SHADER_VARIABLE_DESC w;
        v->GetDesc(&w);
        printf("  var %s at %u size %u flags %u", w.Name, w.StartOffset, w.Size, w.uFlags);
        if (int(w.StartTexture) != -1 || w.TextureSize || int(w.StartSampler) != -1 || w.SamplerSize) printf(" textures %d+%u samplers %d+%u", int(w.StartTexture), w.TextureSize, int(w.StartSampler), w.SamplerSize);
        if (w.DefaultValue) {
            printf(" default ");
            for (UINT k = 0; k < w.Size; k++) printf("%02x", static_cast<uint8_t *>(w.DefaultValue)[k]);
        }
        printf("\n");
        print_type(v->GetType(), "type", 2);
    }
}

static void print_all(ID3D12ShaderReflection *r) {
    D3D12_SHADER_DESC d;
    r->GetDesc(&d);
    D3D12_SIGNATURE_PARAMETER_DESC p;
    for (UINT i = 0; i < d.InputParameters; i++) r->GetInputParameterDesc(i, &p), print("in", p);
    for (UINT i = 0; i < d.OutputParameters; i++) r->GetOutputParameterDesc(i, &p), print("out", p);
    for (UINT i = 0; i < d.PatchConstantParameters; i++) r->GetPatchConstantParameterDesc(i, &p), print("patch", p);
    for (UINT i = 0; i < d.BoundResources; i++) {
        D3D12_SHADER_INPUT_BIND_DESC b;
        r->GetResourceBindingDesc(i, &b);
        printf("bind %s type %d at %u count %u space %u id %u flags %u returns %d dimension %d samples %d\n", b.Name, b.Type, b.BindPoint, b.BindCount, b.Space, b.uID, b.uFlags, b.ReturnType, b.Dimension, int(b.NumSamples));
    }
    for (UINT i = 0; i < d.ConstantBuffers; i++) print_buffer(r->GetConstantBufferByIndex(i));
    UINT x = 0, y = 0, z = 0;
    r->GetThreadGroupSize(&x, &y, &z);
    if (x) printf("group %u %u %u\n", x, y, z);
    UINT stage = d.Version >> 16;
    if (stage == D3D12_SHVER_GEOMETRY_SHADER) printf("geometry input %d topology %d vertices %u instances %u\n", d.InputPrimitive, d.GSOutputTopology, d.GSMaxOutputVertexCount, d.cGSInstanceCount);
    if (stage == D3D12_SHVER_HULL_SHADER) printf("hull input %d points %u output %d partitioning %d domain %d\n", d.InputPrimitive, d.cControlPoints, d.HSOutputPrimitive, d.HSPartitioning, d.TessellatorDomain);
    if (stage == D3D12_SHVER_DOMAIN_SHADER) printf("domain points %u domain %d\n", d.cControlPoints, d.TessellatorDomain);
    printf("flags %x requires %llx sample %d\n", d.Flags, static_cast<unsigned long long>(r->GetRequiresFlags()), r->IsSampleFrequencyShader() ? 1 : 0);
}

static vector<string> words(const string &text) {
    std::istringstream in(text);
    vector<string> all;
    for (string w; in >> w;) all.push_back(w);
    return all;
}

static void judge(const string &path) {
    string file = path.substr(path.find_last_of("/\\") + 1), text;
    if (!load(path, text)) {
        printf("== %s\ncannot be read\n", file.c_str());
        return;
    }
    std::map<string, vector<string>> head;
    std::istringstream lines(text);
    for (string line; std::getline(lines, line) && line.compare(0, 3, "// ") == 0;) {
        vector<string> w = words(line.substr(3));
        if (!w.empty() && !head.count(w[0])) head[w[0]] = vector<string>(w.begin() + 1, w.end());
    }
    vector<string> profiles = head["profile"];
    if (profiles.empty() && !head["stage"].empty())
        for (const string &m : head["models"]) profiles.push_back(head["stage"][0] + "_" + m);
    string entry = head["entry"].empty() ? "main" : head["entry"][0];
    UINT flags = head["flags"].empty() ? 0 : UINT(strtoul(head["flags"][0].c_str(), nullptr, 16));
    for (const string &profile : profiles) {
        printf("== %s %s\n", file.c_str(), profile.c_str());
        string major = profile.size() > 3 ? profile.substr(3, 1) : "", minor = profile.size() > 5 ? profile.substr(5) : "";
        D3D_SHADER_MACRO macros[] = {{"__SHADER_TARGET_MAJOR", major.c_str()}, {"__SHADER_TARGET_MINOR", minor.c_str()}, {major == "4" && minor == "0" ? "sample" : nullptr, ""}, {nullptr, nullptr}};
        Include include;
        ID3DBlob *code = nullptr, *said = nullptr;
        HRESULT hr = D3DCompile(text.data(), text.size(), file.c_str(), macros, &include, entry.c_str(), profile.c_str(), flags, 0, &code, &said);
        if (said) printf("%s", bare(static_cast<char *>(said->GetBufferPointer())).c_str());
        if (FAILED(hr)) {
            printf("fails %08lx\n", static_cast<unsigned long>(hr));
            continue;
        }
        if (messages) {
            printf("compiles\n");
            continue;
        }
        ID3D12ShaderReflection *r = nullptr;
        hr = D3DReflect(code->GetBufferPointer(), code->GetBufferSize(), __uuidof(ID3D12ShaderReflection), reinterpret_cast<void **>(&r));
        if (FAILED(hr)) printf("no reflection %08lx\n", static_cast<unsigned long>(hr));
        else print_all(r);
    }
}

int main(int argc, char **argv) {
    vector<string> files;
    for (int i = 1; i < argc; i++)
        if (!strcmp(argv[i], "-I") && i + 1 < argc) folders.push_back(argv[++i]);
        else if (!strcmp(argv[i], "-m")) messages = true;
        else files.push_back(argv[i]);
    if (files.empty()) {
        fprintf(stderr, "facts [-m] [-I <folder of world.hlsl>] <file.hlsl>...\n");
        return 1;
    }
    for (const string &f : files) {
        size_t cut = f.find_last_of("/\\");
        folders.push_back(cut == string::npos ? "." : f.substr(0, cut));
        judge(f);
        folders.pop_back();
    }
}
