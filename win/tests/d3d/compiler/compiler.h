// What the programs about d3dcompiler_47.dll share: blobs, their parts, and
// text as lines.
#pragma once
#include "../helpers/judge.h"
#include <d3d10shader.h>
#include <d3d11shader.h>
#include <d3d12shader.h>
#include <d3dcompiler.h>
#include <string>
#include <vector>
#pragma comment(lib, "d3dcompiler.lib")
#pragma comment(lib, "dxguid.lib")

using std::string;
using std::vector;

inline unsigned word(const BYTE *bytes, size_t at) {
    unsigned w;
    memcpy(&w, bytes + at, 4);
    return w;
}

// A sum of bytes: FNV-1a.
inline unsigned sum(const void *bytes, size_t size) {
    unsigned h = 2166136261u;
    for (size_t i = 0; i < size; i++) h = (h ^ ((const BYTE *)bytes)[i]) * 16777619u;
    return h;
}

// A container's parts, or how many other bytes.
inline string parts(const void *data, size_t size) {
    const BYTE *b = (const BYTE *)data;
    char text[96];
    if (size < 32 || memcmp(b, "DXBC", 4)) {
        sprintf_s(text, "%zu bytes, sum %08x", size, sum(data, size));
        return text;
    }
    sprintf_s(text, "container of %zu, header %08x:", size, sum(b + 4, 28));
    string all = text;
    for (unsigned i = 0; i < word(b, 28); i++) {
        unsigned at = word(b, 32 + 4 * i), n = word(b, at + 4);
        sprintf_s(text, " %.4s %u %08x", (const char *)b + at, n, sum(b + at + 8, n));
        all += text;
    }
    return all;
}

// The result of a call that gives a blob, and what is in it.
inline void blob(const char *what, HRESULT code, ID3DBlob *made) {
    if (!made) return (void)result(what, code);
    say("%s: %08lx %s", what, code, parts(made->GetBufferPointer(), made->GetBufferSize()).c_str());
    made->Release();
}

// Text of a blob, a line each, without what a compiler says of itself.
// The folder the program is in, which is another one for each side, as DIR.
inline string placeless(string line) {
    char here[MAX_PATH];
    GetCurrentDirectoryA(MAX_PATH, here);
    string plain = here, doubled;
    for (char c : plain) doubled += c == '\\' ? string("\\\\") : string(1, c);
    for (const string &name : {plain, doubled})
        for (size_t at; (at = line.find(name)) != string::npos;) line.replace(at, name.size(), "DIR");
    return line;
}

// `once`: Microsoft's preprocessor says some things twice.
inline void lines(ID3DBlob *text, bool once = false) {
    if (!text) return say("(no text)");
    string all((const char *)text->GetBufferPointer(), text->GetBufferSize());
    say("%zu zeros at the end", all.size() - 1 - all.find_last_not_of('\0'));
    all.resize(strlen(all.c_str()));
    string last;
    for (size_t at = 0; at < all.size();) {
        size_t end = all.find('\n', at);
        if (end == string::npos) end = all.size();
        string line = all.substr(at, end - at);
        const bool again = once && line == last;
        last = line;
        if (!again && line.find("Shader Compiler") == string::npos && line.find("HLSL Compiler") == string::npos) say("|%s", placeless(line).c_str());
        at = end + 1;
    }
    text->Release();
}

// A shader's text: as it is, and with every number and place that can stand
// beside a line.
inline void listing(const char *name, const void *data, size_t size) {
    say("== the listing of %s", name);
    for (UINT flags : {0u, UINT(D3D_DISASM_ENABLE_INSTRUCTION_NUMBERING | D3D_DISASM_ENABLE_INSTRUCTION_OFFSET | D3D_DISASM_DISABLE_DEBUG_INFO | D3D_DISASM_INSTRUCTION_ONLY | D3D_DISASM_PRINT_HEX_LITERALS)}) {
        ID3DBlob *text = nullptr;
        result("D3DDisassemble", D3DDisassemble(data, size, flags, nullptr, &text));
        lines(text);
    }
}
#define LISTING(name) listing(#name, name, sizeof name)
