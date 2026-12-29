// Blobs, the parts of a container and what stripping leaves of it.
// waits: 122
// shader: plain ps_4_0
// shader: corners vs_5_0
// shader: rough ps_5_0
// shader: count cs_5_0
// shader: points hs_5_0
// shader: inner ds_5_0
// shader: rooted ps_5_1
#include "compiler.h"
#include <shaders.h>

static void taken_apart(const char *name, const BYTE *code, size_t size) {
    say("== %s: %s", name, parts(code, size).c_str());
    char what[64];
    for (int part = -1; part <= D3D_BLOB_DEBUG_NAME + 12; part++) {
        ID3DBlob *made = nullptr;
        HRESULT code_ = D3DGetBlobPart(code, size, D3D_BLOB_PART(part), 0, &made);
        sprintf_s(what, "part %d", part);
        blob(what, code_, made);
    }
    for (int part = D3D_BLOB_TEST_ALTERNATE_SHADER; part <= D3D_BLOB_TEST_COMPILE_REPORT + 2; part++) {
        ID3DBlob *made = nullptr;
        HRESULT code_ = D3DGetBlobPart(code, size, D3D_BLOB_PART(part), 0, &made);
        sprintf_s(what, "part %x", part);
        blob(what, code_, made);
    }
    for (UINT flags : {0u, 1u, 2u, 4u, 8u, 16u, 3u, 7u, 31u, 32u, 0x7fffffffu}) {
        ID3DBlob *made = nullptr;
        HRESULT code_ = D3DStripShader(code, size, flags, &made);
        sprintf_s(what, "strip %x", flags);
        blob(what, code_, made);
    }
    ID3DBlob *made = nullptr;
    HRESULT done = D3DGetInputSignatureBlob(code, size, &made);
    blob("inputs", done, made), made = nullptr;
    done = D3DGetOutputSignatureBlob(code, size, &made);
    blob("outputs", done, made), made = nullptr;
    done = D3DGetInputAndOutputSignatureBlob(code, size, &made);
    blob("inputs and outputs", done, made), made = nullptr;
    done = D3DGetDebugInfo(code, size, &made);
    blob("debug", done, made), made = nullptr;
}

// Private data and a root signature put in, replaced and taken out again.
static void put_in(const char *name, const BYTE *code, size_t size) {
    say("== put into %s", name);
    static const BYTE data[] = {1, 2, 3, 4, 5, 6, 7}, more[] = {9, 8, 7, 6, 5, 4, 3, 2, 1};
    ID3DBlob *once = nullptr, *twice = nullptr, *back = nullptr;
    result("D3DSetBlobPart", D3DSetBlobPart(code, size, D3D_BLOB_PRIVATE_DATA, 0, data, sizeof data, &once));
    say("%s", parts(once->GetBufferPointer(), once->GetBufferSize()).c_str());
    HRESULT done = D3DGetBlobPart(once->GetBufferPointer(), once->GetBufferSize(), D3D_BLOB_PRIVATE_DATA, 0, &back);
    blob("private data", done, back), back = nullptr;
    done = D3DSetBlobPart(once->GetBufferPointer(), once->GetBufferSize(), D3D_BLOB_PRIVATE_DATA, 0, more, sizeof more, &twice);
    say("again: %08lx %s", done, parts(twice->GetBufferPointer(), twice->GetBufferSize()).c_str());
    done = D3DStripShader(twice->GetBufferPointer(), twice->GetBufferSize(), D3DCOMPILER_STRIP_PRIVATE_DATA, &back);
    blob("stripped", done, back), back = nullptr;
    done = D3DSetBlobPart(once->GetBufferPointer(), once->GetBufferSize(), D3D_BLOB_PRIVATE_DATA, 0, nullptr, 0, &back);
    blob("nothing put in", done, back), back = nullptr;
    done = D3DSetBlobPart(once->GetBufferPointer(), once->GetBufferSize(), D3D_BLOB_PRIVATE_DATA, 1, data, 4, &back);
    blob("with flags", done, back), back = nullptr;
    for (int part = 0; part <= D3D_BLOB_DEBUG_NAME + 1; part++) {
        char what[64];
        sprintf_s(what, "set part %d", part);
        done = D3DSetBlobPart(code, size, D3D_BLOB_PART(part), 0, data, 4, &back);
        blob(what, done, back), back = nullptr;
    }
    once->Release(), twice->Release();
}

static void root_signatures() {
    say("== a root signature moves");
    ID3DBlob *root = nullptr, *made = nullptr;
    HRESULT done = D3DGetBlobPart(rooted, sizeof rooted, D3D_BLOB_ROOT_SIGNATURE, 0, &root);
    say("%08lx %s", done, parts(root->GetBufferPointer(), root->GetBufferSize()).c_str());
    done = D3DSetBlobPart(plain, sizeof plain, D3D_BLOB_ROOT_SIGNATURE, 0, root->GetBufferPointer(), root->GetBufferSize(), &made);
    blob("into another", done, made), made = nullptr;
    done = D3DSetBlobPart(rooted, sizeof rooted, D3D_BLOB_ROOT_SIGNATURE, 0, root->GetBufferPointer(), root->GetBufferSize(), &made);
    blob("again", done, made), made = nullptr;
    root->Release();
}

static void what_is_wrong() {
    say("== what is wrong");
    vector<BYTE> code(plain, plain + sizeof plain);
    ID3DBlob *made = nullptr;
    HRESULT done = D3DGetBlobPart(nullptr, 100, D3D_BLOB_INPUT_SIGNATURE_BLOB, 0, &made);
    blob("no bytes", done, made), made = nullptr;
    done = D3DGetBlobPart(plain, sizeof plain, D3D_BLOB_INPUT_SIGNATURE_BLOB, 1, &made);
    blob("flags", done, made), made = nullptr;
    result("nowhere to put it", D3DGetBlobPart(plain, sizeof plain, D3D_BLOB_INPUT_SIGNATURE_BLOB, 0, nullptr));
    for (size_t size : {size_t(0), size_t(4), size_t(31), size_t(32), size_t(100), sizeof plain - 1}) {
        char what[64];
        sprintf_s(what, "only %d", size == sizeof plain - 1 ? -1 : int(size));
        done = D3DGetBlobPart(plain, size, D3D_BLOB_INPUT_SIGNATURE_BLOB, 0, &made);
        blob(what, done, made), made = nullptr;
        done = D3DStripShader(plain, size, 1, &made);
        blob("  stripped", done, made), made = nullptr;
    }
    code.resize(code.size() + 8);
    done = D3DGetBlobPart(code.data(), code.size(), D3D_BLOB_INPUT_SIGNATURE_BLOB, 0, &made);
    blob("bytes behind it", done, made), made = nullptr;
    code[4] ^= 1;
    done = D3DGetBlobPart(code.data(), code.size(), D3D_BLOB_INPUT_SIGNATURE_BLOB, 0, &made);
    blob("a wrong sum", done, made), made = nullptr;
    done = D3DStripShader(code.data(), code.size(), 1, &made);
    blob("  stripped", done, made), made = nullptr;
    code[0] = 'X';
    done = D3DGetBlobPart(code.data(), code.size(), D3D_BLOB_INPUT_SIGNATURE_BLOB, 0, &made);
    blob("another name", done, made), made = nullptr;
    done = D3DStripShader(code.data(), code.size(), 1, &made);
    blob("  stripped", done, made), made = nullptr;
}

static void blobs() {
    say("== blobs");
    ID3DBlob *made = nullptr, *same = nullptr;
    need("D3DCreateBlob", D3DCreateBlob(100, &made));
    say("%zu", made->GetBufferSize());
    say("aligned %d", (size_t)made->GetBufferPointer() % 8 == 0);
    result("ID3D10Blob", made->QueryInterface(__uuidof(ID3D10Blob), (void **)&same));
    say("the same %d, left %lu", same == made, same->Release());
    result("IUnknown", made->QueryInterface(__uuidof(IUnknown), (void **)&same));
    say("the same %d, left %lu", same == made, same->Release());
    result("another", made->QueryInterface(__uuidof(ID3D11Device), (void **)&same));
    say("%d, left %lu", same == nullptr, made->Release());
    made = nullptr;
    HRESULT done = D3DCreateBlob(0, &made);
    say("of nothing: %08lx, made %d", done, made != nullptr);
    if (made) say("%zu, somewhere %d", made->GetBufferSize(), made->GetBufferPointer() != nullptr), made->Release();
    result("nowhere", D3DCreateBlob(4, nullptr));
}

static void files() {
    say("== files");
    WCHAR name[MAX_PATH], folder[MAX_PATH];
    GetTempPathW(MAX_PATH, folder);
    GetTempFileNameW(folder, L"d3d", 0, name);
    ID3DBlob *made = nullptr, *back = nullptr;
    need("D3DCreateBlob", D3DCreateBlob(5, &made));
    memcpy(made->GetBufferPointer(), "hello", 5);
    result("over a file", D3DWriteBlobToFile(made, name, FALSE));
    result("over it all the same", D3DWriteBlobToFile(made, name, TRUE));
    HRESULT done = D3DReadFileToBlob(name, &back);
    blob("read", done, back), back = nullptr;
    DeleteFileW(name);
    result("a new file", D3DWriteBlobToFile(made, name, FALSE));
    HANDLE empty = CreateFileW(name, GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, 0, nullptr);
    CloseHandle(empty);
    done = D3DReadFileToBlob(name, &back);
    blob("an empty one", done, back), back = nullptr;
    DeleteFileW(name);
    done = D3DReadFileToBlob(name, &back);
    blob("no file", done, back), back = nullptr;
    made->Release();
}

int main() {
    blobs();
#define ALL(name) taken_apart(#name, name, sizeof name)
    ALL(plain), ALL(corners), ALL(rough), ALL(count), ALL(points), ALL(inner), ALL(rooted);
    put_in("plain", plain, sizeof plain), put_in("rooted", rooted, sizeof rooted);
    root_signatures();
    what_is_wrong();
    files();
}
