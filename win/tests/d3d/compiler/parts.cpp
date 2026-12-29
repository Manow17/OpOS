// Containers with parts of every name: which one each function finds, and
// which ones stripping takes away.
// waits: 122
// shader: plain ps_4_0
#include "crafted.h"
#include <shaders.h>

static const char *const NAMES[] = {"RDEF", "STAT", "SDBG", "SPDB", "ILDB", "ILDN", "Aon9", "XNAP", "XNAS", "PRIV", "RTS0", "SFI0", "HASH", "PSV0", "RDAT",
                                    "IFCE", "DXIL", "LIBF", "LIBH", "LFS0", "FX10", "PCSG", "ISG1", "OSG1", "PSG1", "OSG5", "TEST", "TALT", "SHEX", "VERS", "SRCI", "CMNT"};

static ID3DBlob *stripped(const vector<BYTE> &all, UINT flags, HRESULT *code) {
    ID3DBlob *made = nullptr;
    *code = D3DStripShader(all.data(), all.size(), flags, &made);
    return made;
}

int main() {
    const vector<Part> own = parts_of(plain, sizeof plain);
    vector<BYTE> all = container(own);
    say("put together again: the same %d", all.size() == sizeof plain && !memcmp(all.data(), plain, all.size()));
    HRESULT code;
    char what[64];
    for (const char *name : NAMES) {
        vector<Part> more = own;
        more.push_back({name, {1, 2, 3, 4, 5, 6, 7, 8}});
        all = container(more);
        say("== with %s", name);
        for (int part = 0; part <= D3D_BLOB_DEBUG_NAME; part++) {
            ID3DBlob *made = nullptr;
            code = D3DGetBlobPart(all.data(), all.size(), D3D_BLOB_PART(part), 0, &made);
            sprintf_s(what, "part %d", part);
            if (part > D3D_BLOB_INPUT_AND_OUTPUT_SIGNATURE_BLOB && code != E_FAIL || part <= D3D_BLOB_INPUT_AND_OUTPUT_SIGNATURE_BLOB && strstr(name, "SG")) blob(what, code, made);
            else if (made) made->Release();
        }
        for (UINT flags = 0; flags <= 32; flags = flags ? flags * 2 : 1) {
            sprintf_s(what, "strip %x", flags);
            ID3DBlob *made = stripped(all, flags, &code);
            if (!made || made->GetBufferSize() != all.size()) blob(what, code, made);
            else made->Release();
        }
    }
    say("== the same part twice");
    vector<Part> twice = own;
    for (const char *name : {"PRIV", "RDEF", "ISGN", "RTS0", "PRIV"}) twice.push_back({name, {BYTE(twice.size()), 2, 3, 4}});
    all = container(twice);
    for (int part : {0, 1, 2, 10, 11}) {
        ID3DBlob *made = nullptr;
        code = D3DGetBlobPart(all.data(), all.size(), D3D_BLOB_PART(part), 0, &made);
        sprintf_s(what, "part %d", part);
        blob(what, code, made);
    }
    for (UINT flags : {1u, 8u, 16u}) {
        sprintf_s(what, "strip %x", flags);
        ID3DBlob *made = stripped(all, flags, &code);
        blob(what, code, made);
    }
    ID3DBlob *made = nullptr;
    code = D3DSetBlobPart(all.data(), all.size(), D3D_BLOB_PRIVATE_DATA, 0, "abc", 3, &made);
    blob("set", code, made);

    say("== parts missing");
    for (size_t gone = 0; gone <= own.size(); gone++) {
        vector<Part> fewer = own;
        if (gone < own.size()) fewer.erase(fewer.begin() + gone);
        else fewer.clear();
        all = container(fewer);
        say("%s", parts(all.data(), all.size()).c_str());
        for (int part : {0, 1, 2, 4}) {
            made = nullptr;
            code = D3DGetBlobPart(all.data(), all.size(), D3D_BLOB_PART(part), 0, &made);
            sprintf_s(what, "part %d", part);
            blob(what, code, made);
        }
        made = stripped(all, 1, &code);
        blob("strip 1", code, made);
        made = nullptr;
        code = D3DSetBlobPart(all.data(), all.size(), D3D_BLOB_PRIVATE_DATA, 0, "abc", 3, &made);
        blob("set", code, made);
    }

    say("== broken ones with the right sum");
    auto broken = [&](const char *how, size_t at, unsigned w) {
        all = container(own);
        memcpy(&all[at], &w, 4);
        seal(all);
        made = nullptr;
        code = D3DGetBlobPart(all.data(), all.size(), D3D_BLOB_INPUT_SIGNATURE_BLOB, 0, &made);
        blob(how, code, made);
        made = stripped(all, 1, &code);
        blob("  stripped", code, made);
    };
    broken("version 2", 20, 2), broken("size", 24, 100), broken("too many parts", 28, 100000), broken("no parts", 28, 0), broken("a wild place", 36, 0xfffffff0);
    broken("a place at the end", 36, unsigned(sizeof plain) - 4), broken("a wild size", word(plain, 36) + 4, 0xfffffff0), broken("an odd place", 36, word(plain, 36) + 1);
}
