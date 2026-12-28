// A mod's `dxgi.dll` beside a game, which loads the system's: what overlays
// and shader mods do.
//
// The program is all three. It copies itself into a folder of its own as the
// game and, made a DLL, as the mod's dxgi.dll, and runs the game there.
// waits: 113
// check: 113-proxy-dxgi
#include "../helpers/judge.h"
#include <string>
#include <vector>
#pragma comment(lib, "dxgi.lib")
#pragma comment(linker, "/export:CreateDXGIFactory1=mod_factory")
#pragma comment(linker, "/export:ModsCalls=mod_calls,data")
#pragma comment(linker, "/export:ModsReal=mod_real,data")
#pragma comment(linker, "/export:ModsEntry=mod_entry")

static const wchar_t REAL[] = L"REAL_DXGI", OURS[] = L"REAL_OPD3D";

// ---- The mod: nothing of the C library runs in it -----------------------------

extern "C" {
UINT mod_calls = 0;
HMODULE mod_real = nullptr;

BOOL WINAPI mod_entry(HINSTANCE, DWORD, void *) { return TRUE; }

HRESULT WINAPI mod_factory(REFIID iid, void **out) {
    typedef HRESULT(WINAPI * Make)(REFIID, void **);
    wchar_t path[MAX_PATH];
    mod_calls++;
    // (Ours leads into opd3d.dll, which on Windows only its folder has.)
    if (GetEnvironmentVariableW(OURS, path, MAX_PATH)) LoadLibraryExW(path, nullptr, LOAD_WITH_ALTERED_SEARCH_PATH);
    if (!mod_real && GetEnvironmentVariableW(REAL, path, MAX_PATH)) mod_real = LoadLibraryExW(path, nullptr, LOAD_WITH_ALTERED_SEARCH_PATH);
    auto make = (Make)GetProcAddress(mod_real, "CreateDXGIFactory1");
    return make ? make(iid, out) : E_FAIL;
}
}

// ---- The game --------------------------------------------------------------------

static std::wstring folder_of(HMODULE module) {
    wchar_t path[MAX_PATH] = L"";
    GetModuleFileNameW(module, path, MAX_PATH);
    std::wstring all = path;
    return all.substr(0, all.find_last_of(L'\\'));
}

static int game() {
    IDXGIFactory4 *factory = nullptr;
    IDXGIAdapter *warp = nullptr;
    DXGI_ADAPTER_DESC desc = {};
    const HMODULE mod = GetModuleHandleW(L"dxgi.dll");
    say("the mod is beside the game: %d", folder_of(mod) == folder_of(nullptr));
    result("CreateDXGIFactory1", CreateDXGIFactory1(IID_PPV_ARGS(&factory)));
    if (!factory) return 1;
    say("through the mod: %u", *(const UINT *)GetProcAddress(mod, "ModsCalls"));
    const HMODULE real = *(const HMODULE *)GetProcAddress(mod, "ModsReal");
    say("the system's is another of the same name: %d", real && real != mod && folder_of(real) != folder_of(mod));
    say("the name still means the mod: %d", GetModuleHandleW(L"dxgi.dll") == mod);
    need("EnumWarpAdapter", factory->EnumWarpAdapter(IID_PPV_ARGS(&warp)));
    result("GetDesc", warp->GetDesc(&desc));
    say("%ls %04x:%04x", desc.Description, desc.VendorId, desc.DeviceId);
    warp->Release();
    say("left: %lu", factory->Release());
    return 0;
}

// ---- And who sets it up ------------------------------------------------------------

static std::vector<char> read(const wchar_t *path) {
    FILE *f = nullptr;
    std::vector<char> all;
    if (_wfopen_s(&f, path, L"rb")) judge::end(judge::FAILED_CALL, "%ls is not to be read", path);
    fseek(f, 0, SEEK_END), all.resize(ftell(f)), rewind(f);
    all.resize(fread(all.data(), 1, all.size(), f));
    fclose(f);
    return all;
}

static void write(const std::wstring &path, const std::vector<char> &all) {
    FILE *f = nullptr;
    if (_wfopen_s(&f, path.c_str(), L"wb") || fwrite(all.data(), 1, all.size(), f) != all.size()) judge::end(judge::FAILED_CALL, "%ls is not to be written", path.c_str());
    fclose(f);
}

// A program's file made a DLL: its entry point is the mod's, and it does not
// ask for the DLL that it is.
static void make_dll(std::vector<char> &file) {
    auto *nt = (IMAGE_NT_HEADERS *)(file.data() + ((IMAGE_DOS_HEADER *)file.data())->e_lfanew);
    auto at = [&](DWORD address) {
        auto *section = IMAGE_FIRST_SECTION(nt);
        while (address - section->VirtualAddress >= section->SizeOfRawData) section++;
        return file.data() + section->PointerToRawData + (address - section->VirtualAddress);
    };
    auto *exe = (const char *)GetModuleHandleW(nullptr);
    nt->FileHeader.Characteristics |= IMAGE_FILE_DLL;
    nt->OptionalHeader.AddressOfEntryPoint = (DWORD)((const char *)GetProcAddress((HMODULE)exe, "ModsEntry") - exe);
    auto *first = (IMAGE_IMPORT_DESCRIPTOR *)at(nt->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT].VirtualAddress);
    auto *last = first, *own = first;
    while (last[1].Name) last++;
    while (_stricmp(at(own->Name), "dxgi.dll")) own++;
    *own = *last;
    *last = {};
}

int main(int count, char **) {
    if (count > 1) return game();
    wchar_t own[MAX_PATH], real[MAX_PATH];
    GetModuleFileNameW(nullptr, own, MAX_PATH);
    GetModuleFileNameW(GetModuleHandleW(L"dxgi.dll"), real, MAX_PATH);
    SetEnvironmentVariableW(REAL, real);
    if (GetModuleFileNameW(GetModuleHandleW(L"opd3d.dll"), real, MAX_PATH) && judge::ours()) SetEnvironmentVariableW(OURS, real);
    const std::wstring folder = folder_of(nullptr) + L"\\game", exe = folder + L"\\game.exe";
    CreateDirectoryW(folder.c_str(), nullptr);
    std::vector<char> file = read(own);
    write(exe, file);
    make_dll(file);
    write(folder + L"\\dxgi.dll", file);

    STARTUPINFOW how = {sizeof how};
    PROCESS_INFORMATION made = {};
    std::wstring line = L"\"" + exe + L"\" game";
    if (!CreateProcessW(exe.c_str(), line.data(), nullptr, nullptr, TRUE, 0, nullptr, folder.c_str(), &how, &made)) judge::end(judge::FAILED_CALL, "no game: %lu", GetLastError());
    WaitForSingleObject(made.hProcess, INFINITE);
    DWORD code = 99;
    GetExitCodeProcess(made.hProcess, &code);
    CloseHandle(made.hThread), CloseHandle(made.hProcess);
    say("the game ends with %lx", code);
}
