// D3DCompile and its kin: codes, messages, and what is known of the shader.
// waits: 122
#include "include.h"
#include <stdio.h>

static const char *GOOD = "float4 main(float4 c : COLOR) : SV_Target { return c * 2; }\n";

// Which parts there are, and what reflection says in short.
static void about(ID3DBlob *code) {
    const BYTE *b = (const BYTE *)code->GetBufferPointer();
    string names;
    for (unsigned i = 0; i < word(b, 28); i++) names += " " + string((const char *)b + word(b, 32 + 4 * i), 4);
    ID3D11ShaderReflection *r = nullptr;
    HRESULT found = D3DReflect(b, code->GetBufferSize(), IID_ID3D11ShaderReflection, (void **)&r);
    D3D11_SHADER_DESC d = {};
    if (r) r->GetDesc(&d), r->Release();
    say("  code:%s; %08lx version %x flags %x, %u in, %u out, %u buffers, %u bound", names.c_str(), found, d.Version, d.Flags, d.InputParameters, d.OutputParameters, d.ConstantBuffers, d.BoundResources);
    code->Release();
}

static void done(const char *what, HRESULT code, ID3DBlob *made, ID3DBlob *messages) {
    result(what, code);
    if (made) about(made);
    if (messages) lines(messages);
}

static void compile(const char *what, const string &source, const char *entry = "main", const char *profile = "ps_5_0", UINT flags = 0, UINT more = 0, const char *name = "one.hlsl", const D3D_SHADER_MACRO *macros = nullptr, ID3DInclude *files = nullptr) {
    ID3DBlob *made = nullptr, *messages = nullptr;
    HRESULT code = D3DCompile(source.data(), source.size(), name, macros, files, entry, profile, flags, more, &made, &messages);
    done(what, code, made, messages);
}

static void put(const char *name, const char *text) {
    FILE *f = nullptr;
    if (!fopen_s(&f, name, "wb")) fputs(text, f), fclose(f);
}

int main() {
    say("== sources");
    compile("good", GOOD);
    compile("nothing", "");
    compile("a warning", "float4 main(float4 c : COLOR) : SV_Target { int i = c.x; return (float3)c.xyzw.x + i; }");
    compile("a warning alone", "float4 main(float4 c : COLOR) : SV_Target { int2 i = c; return i.xyxy; }");
    compile("an error", "float4 main() : SV_Target { return x; }");
    compile("two errors", "float4 main() : SV_Target { return x; }\nfloat f() { return y; }");
    compile("bytes that are not text", string("float4 \x80;\0", 10));

    say("== entries and profiles");
    compile("no entry", GOOD, nullptr);
    compile("an empty entry", GOOD, "");
    compile("another entry", GOOD, "other");
    for (const char *profile : {"", "ps", "ps_5", "ps_5_2", "ps_6_0", "PS_5_0", "xs_5_0", "vs_5_0", "ps_4_0", "ps_4_1", "ps_5_1", "lib_9_9", "ps_4_0 "}) compile(profile, GOOD, "main", profile);

    say("== flags");
    for (int bit = 0; bit < 32; bit++) {
        if (bit == 0 || bit == 22 || bit == 23) continue; // debug parts, which ours does not write
        char what[32];
        sprintf_s(what, "bit %d", bit);
        compile(what, "float4x4 m; float4 main(float4 c : COLOR) : SV_Target { return mul(m, c); }", "main", "ps_5_0", 1u << bit);
    }
    compile("both orders", GOOD, "main", "ps_5_0", D3DCOMPILE_PACK_MATRIX_COLUMN_MAJOR | D3DCOMPILE_PACK_MATRIX_ROW_MAJOR);
    compile("strict and lax", GOOD, "main", "ps_5_0", D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_ENABLE_BACKWARDS_COMPATIBILITY);
    compile("with and without branches", GOOD, "main", "ps_5_0", D3DCOMPILE_AVOID_FLOW_CONTROL | D3DCOMPILE_PREFER_FLOW_CONTROL);
    compile("level 3, skipped", GOOD, "main", "ps_5_0", D3DCOMPILE_OPTIMIZATION_LEVEL3 | D3DCOMPILE_SKIP_OPTIMIZATION);
    compile("warnings are errors", "float4 main(float4 c : COLOR) : SV_Target { int2 i = c; return i.xyxy; }", "main", "ps_5_0", D3DCOMPILE_WARNINGS_ARE_ERRORS);
    for (int bit = 0; bit < 8; bit++) {
        char what[32];
        sprintf_s(what, "second flags, bit %d", bit);
        compile(what, GOOD, "main", "ps_5_0", 0, 1u << bit);
    }

    say("== names, macros and files");
    {
        // It is called after the place of its text.
        const string source = "float4 main() : SV_Target { return x; }";
        char name[32];
        sprintf_s(name, "Shader@0x%p(1,36)", source.data());
        ID3DBlob *made = nullptr, *messages = nullptr;
        result("no name", D3DCompile(source.data(), source.size(), nullptr, nullptr, nullptr, "main", "ps_5_0", 0, 0, &made, &messages));
        say("  its place %d", messages && strstr((const char *)messages->GetBufferPointer(), name) != nullptr);
    }
    compile("an empty name", "float4 main() : SV_Target { return x; }", "main", "ps_5_0", 0, 0, "");
    compile("a name with a folder", "float4 main() : SV_Target { return x; }", "main", "ps_5_0", 0, 0, "a/../b//c.hlsl");
    const D3D_SHADER_MACRO macros[] = {{"T", "float4"}, {"NOTHING", nullptr}, {nullptr, nullptr}};
    compile("macros", "T main() : SV_Target { NOTHING return 1; }", "main", "ps_5_0", 0, 0, "one.hlsl", macros);
    Files files;
    files.all = {{"a.h", "#include \"b.h\"\nfloat4 a() { return b(); }"}, {"b.h", "float4 b() { return 3; }\n"}, {"bad.h", "\nfloat4 a() { return z; }"}, {"nest.h", "#include \"none.h\"\n"}, {"empty.h", ""}};
    compile("files", "#include \"a.h\"\nfloat4 main() : SV_Target { return a(); }", "main", "ps_5_0", 0, 0, "one.hlsl", nullptr, &files);
    compile("an error in one", "#include \"bad.h\"\nfloat4 main() : SV_Target { return a(); }", "main", "ps_5_0", 0, 0, "one.hlsl", nullptr, &files);
    compile("one that is not there", "#include \"nest.h\"\nfloat4 main() : SV_Target { return 1; }", "main", "ps_5_0", 0, 0, "one.hlsl", nullptr, &files);
    compile("nothing in one", "#include \"empty.h\"\nfloat4 main() : SV_Target { return 1; }", "main", "ps_5_0", 0, 0, "one.hlsl", nullptr, &files);
    compile("nobody gives any", "#include \"a.h\"\nfloat4 main() : SV_Target { return 1; }");

    say("== files on the disk");
    CreateDirectoryA("sub", nullptr);
    put("top.hlsl", "#include \"sub/one.h\"\nfloat4 main() : SV_Target { return one(); }\n");
    put("sub/one.h", "#include \"two.h\"\nfloat4 one() { return two(); }\n");
    put("sub/two.h", "float4 two() { return 2; }\n");
    put("wrong.hlsl", "#include \"sub/one.h\"\n#include <none.h>\nfloat4 main() : SV_Target { return one(); }\n");
    put("empty.hlsl", "");
    put("here.h", "float4 here() { return 4; }\n");
    put("both.h", "#define N 1\n");
    put("sub/both.h", "#define N 2\nfloat only_here;\n");
    put("sub/empty.h", "");
    put("sub/error.hlsl", "#include \"two.h\"\nfloat4 main() : SV_Target { return three(); }\n");
    for (ID3DInclude *with : {(ID3DInclude *)nullptr, D3D_COMPILE_STANDARD_FILE_INCLUDE})
        for (const wchar_t *name : {L"top.hlsl", L"wrong.hlsl", L"none.hlsl", L"empty.hlsl", L"sub/error.hlsl", L"sub", L""}) {
            ID3DBlob *made = nullptr, *messages = nullptr;
            char what[64];
            sprintf_s(what, "%ls%s", name, with ? " with files" : "");
            HRESULT code = D3DCompileFromFile(name, nullptr, with, "main", "ps_5_0", 0, 0, &made, &messages);
            done(what, code, made, messages);
        }
    compile("from memory, beside a file", "#include \"one.h\"\nfloat4 main() : SV_Target { return one(); }", "main", "ps_5_0", 0, 0, "sub/three.hlsl", nullptr, D3D_COMPILE_STANDARD_FILE_INCLUDE);
    compile("from memory, not beside it", "#include \"here.h\"\nfloat4 main() : SV_Target { return here(); }", "main", "ps_5_0", 0, 0, "sub/three.hlsl", nullptr, D3D_COMPILE_STANDARD_FILE_INCLUDE);
    compile("from memory, in both folders", "#include \"both.h\"\nfloat4 main() : SV_Target { return only_here; }", "main", "ps_5_0", 0, 0, "sub/three.hlsl", nullptr, D3D_COMPILE_STANDARD_FILE_INCLUDE);
    compile("from memory, with nothing in it", "#include \"empty.h\"\nfloat4 main() : SV_Target { return 1; }", "main", "ps_5_0", 0, 0, "sub/three.hlsl", nullptr, D3D_COMPILE_STANDARD_FILE_INCLUDE);
    compile("from memory, in brackets", "#include <two.h>\nfloat4 main() : SV_Target { return two(); }", "main", "ps_5_0", 0, 0, "sub/three.hlsl", nullptr, D3D_COMPILE_STANDARD_FILE_INCLUDE);
    compile("from memory, up a folder", "#include \"..\\here.h\"\nfloat4 main() : SV_Target { return here(); }", "main", "ps_5_0", 0, 0, "sub/three.hlsl", nullptr, D3D_COMPILE_STANDARD_FILE_INCLUDE);
    char whole[MAX_PATH];
    GetFullPathNameA("here.h", MAX_PATH, whole, nullptr);
    compile("from memory, a whole path", "#include \"" + string(whole) + "\"\nfloat4 main() : SV_Target { return here(); }", "main", "ps_5_0", 0, 0, "sub/three.hlsl", nullptr, D3D_COMPILE_STANDARD_FILE_INCLUDE);
    compile("from memory, without a name", "#include \"sub/two.h\"\nfloat4 main() : SV_Target { return two(); }", "main", "ps_5_0", 0, 0, nullptr, nullptr, D3D_COMPILE_STANDARD_FILE_INCLUDE);
    for (const char *name : {"top.hlsl", "wrong.hlsl", "empty.hlsl", "here.h", "both.h", "sub/both.h", "sub/empty.h", "sub/error.hlsl", "sub/one.h", "sub/two.h"}) DeleteFileA(name);
    RemoveDirectoryA("sub");

    say("== what is wrong");
    ID3DBlob *made = nullptr, *messages = nullptr;
    const size_t size = strlen(GOOD);
    result("nothing", D3DCompile(nullptr, 5, "x", nullptr, nullptr, "main", "ps_5_0", 0, 0, &made, &messages));
    result("nowhere", D3DCompile(GOOD, size, "x", nullptr, nullptr, "main", "ps_5_0", 0, 0, nullptr, &messages));
    result("no messages", D3DCompile("x", 1, "x", nullptr, nullptr, "main", "ps_5_0", 0, 0, &made, nullptr));
    result("no file", D3DCompileFromFile(nullptr, nullptr, nullptr, "main", "ps_5_0", 0, 0, &made, &messages));
    for (UINT flags : {0u, 1u, 2u, 4u, 8u}) {
        made = messages = nullptr;
        HRESULT code = D3DCompile2(GOOD, size, "one.hlsl", nullptr, nullptr, "main", "ps_5_0", 0, 0, flags, nullptr, 0, &made, &messages);
        done("second data, none", code, made, messages);
        made = messages = nullptr;
        code = D3DCompile2(GOOD, size, "one.hlsl", nullptr, nullptr, "main", "ps_5_0", 0, 0, flags, GOOD, size, &made, &messages);
        done("second data, wrong", code, made, messages);
    }
}
