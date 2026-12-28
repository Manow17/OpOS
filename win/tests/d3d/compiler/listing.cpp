// Disassembly: its flags, its regions, where instructions stand, and what it
// says of containers that lack parts or have strange words in them.
// waits: 122
// shader: shader ps_5_0
#include "crafted.h"
#include <shaders.h>

static void whole(const char *what, const void *data, size_t size, UINT flags, const char *remark) {
    ID3DBlob *text = nullptr;
    result(what, D3DDisassemble(data, size, flags, remark, &text));
    if (text) lines(text);
}

static void region(UINT flags, SIZE_T from, SIZE_T count, const char *remark = nullptr) {
    ID3DBlob *text = nullptr;
    SIZE_T end = 77;
    HRESULT code = D3DDisassembleRegion(shader, sizeof shader, flags, remark, from, count, &end, &text);
    say("%zu lines from %zu, flags %x: %08lx, up to %zu", count, from, flags, code, end);
    if (text) lines(text);
}

static void places(UINT flags, SIZE_T first, SIZE_T count, bool all) {
    SIZE_T at[128], total = 77;
    for (SIZE_T &x : at) x = 7;
    HRESULT code = D3DGetTraceInstructionOffsets(shader, sizeof shader, flags, first, count, at, all ? &total : nullptr);
    string line;
    for (SIZE_T i = 0; i < 128 && at[i] != 7; i++) line += " " + std::to_string(at[i]);
    say("%zu places from %zu, flags %x: %08lx, %zu in all:%s", count, first, flags, code, total, line.c_str());
}

// Every value in one word of a part; the lines that are others than before.
static void values(const char *what, const char *part, size_t at, const vector<unsigned> &all) {
    const auto text = [](const vector<Part> &parts) {
        const vector<BYTE> made = container(parts);
        ID3DBlob *text = nullptr;
        vector<string> lines;
        if (FAILED(D3DDisassemble(made.data(), made.size(), 0, nullptr, &text))) return lines;
        string line;
        for (const char *c = (const char *)text->GetBufferPointer(); *c; c++)
            if (*c == '\n') lines.push_back(line), line = "";
            else line += *c;
        text->Release();
        return lines;
    };
    const vector<Part> own = parts_of(shader, sizeof shader);
    const vector<string> before = text(own);
    say("== %s", what);
    for (unsigned value : all) {
        vector<Part> parts = own;
        for (Part &p : parts)
            if (p.name == part) memcpy(&p.data[at], &value, 4);
        const vector<string> now = text(parts);
        say("%x: %zu lines", value, now.size());
        for (size_t i = 0; i < now.size() && now.size() == before.size(); i++)
            if (now[i] != before[i]) say("|%s", now[i].c_str());
    }
}

int main() {
    const UINT most = D3D_DISASM_ENABLE_DEFAULT_VALUE_PRINTS | D3D_DISASM_ENABLE_INSTRUCTION_NUMBERING | D3D_DISASM_DISABLE_DEBUG_INFO | D3D_DISASM_ENABLE_INSTRUCTION_OFFSET | D3D_DISASM_INSTRUCTION_ONLY | D3D_DISASM_PRINT_HEX_LITERALS;
    char what[64];
    for (UINT flags = 0; flags <= most; flags += 2) {
        sprintf_s(what, "== flags %x", flags);
        if (!(flags & ~most)) whole(what, shader, sizeof shader, flags, flags & 4 ? "// a remark\nof mine" : nullptr);
    }
    for (UINT flags : {8u, 0x100u, 0x80000000u}) whole("flags there are not", shader, sizeof shader, flags, nullptr);

    say("== regions");
    region(0, 0, 0), region(0, 0, 1, "mine"), region(0, 0, 2), region(0, 4, 1), region(0, 8, 1), region(0x24, 0, 100000), region(0x64, 9, 3), region(0x24, 200, 4), region(0xe4, 300, 2);
    region(8, 0, 1), region(0, 1000000, 1), region(0, SIZE_MAX, 1), region(0, 0, SIZE_MAX);

    say("== places");
    places(0, 0, 0, true), places(0, 0, 3, true), places(0, 2, 100, true), places(0, 2, 5, false), places(1, 0, 100, true), places(1, 3, 2, true), places(0, 1000, 5, true), places(2, 0, 5, true), places(4, 0, 5, true);

    say("== without parts");
    const vector<Part> own = parts_of(shader, sizeof shader);
    for (size_t i = 0; i < own.size(); i++) {
        vector<Part> parts = own;
        parts.erase(parts.begin() + i);
        const vector<BYTE> all = container(parts);
        whole(own[i].name.c_str(), all.data(), all.size(), 0, nullptr);
    }

    vector<unsigned> few, systems;
    for (unsigned i = 0; i < 24; i++) few.push_back(i), systems.push_back(i);
    for (unsigned i = 62; i < 74; i++) systems.push_back(i);
    vector<unsigned> bits;
    for (unsigned i = 0; i < 32; i++) bits.push_back(1u << i);
    size_t sampler = 0, storage = 0, picture = 0;
    unsigned buffer = 0, variable = 0, type = 0;
    for (const Part &p : own)
        if (p.name == "RDEF") {
            const unsigned bound = word(p.data.data(), 12);
            sampler = bound, picture = bound + 32, storage = bound + 64;
            buffer = word(p.data.data(), 4), variable = word(p.data.data(), buffer + 8), type = word(p.data.data(), variable + 16);
        }
    values("what needs it has", "SFI0", 0, bits);
    values("kinds of what is bound", "RDEF", picture + 4, few);
    values("what a texture gives", "RDEF", picture + 8, few);
    values("its dimension", "RDEF", picture + 12, few);
    values("its flags", "RDEF", picture + 28, few);
    values("its place", "RDEF", picture + 20, {1000, 0x7fffffff, 0xffffffff});
    values("how many", "RDEF", picture + 24, {0, 7, 1000000, 0xffffffff});
    values("a sampler's flags", "RDEF", sampler + 28, few);
    values("storage's kinds", "RDEF", storage + 4, few);
    values("kinds of buffers", "RDEF", buffer + 20, few);
    values("a variable's flags", "RDEF", variable + 12, few);
    values("its place", "RDEF", variable + 4, {1000, 100000, 0xffffffff});
    values("its class", "RDEF", type, {3 << 16, 3 << 16 | 1, 3 << 16 | 2, 3 << 16 | 3, 3 << 16 | 4});
    vector<unsigned> numbers;
    for (unsigned i = 0; i < 64; i++) numbers.push_back(i << 16 | 1);
    values("its type", "RDEF", type, numbers);
    values("its length", "RDEF", type + 8, {1, 2, 0xffff});
    values("a name's meaning", "OSGN", 16, systems);
    values("its type", "OSGN", 20, few);
    values("its register", "OSGN", 24, {5, 100, 0xffffffff});
    values("its masks", "OSGN", 28, {0, 0xf, 0x0f0f, 0x503, 0xa0f, 0xf0a});
    for (unsigned at : {0u, 28u, 30u, 31u, 32u, 33u}) {
        sprintf_s(what, "count %u", at);
        values(what, "STAT", 4 * at, few);
    }

    say("== what is wrong");
    vector<BYTE> all(shader, shader + sizeof shader);
    ID3DBlob *text = nullptr;
    SIZE_T end = 7;
    whole("nothing", nullptr, 100, 0, nullptr);
    whole("too short", all.data(), all.size() - 1, 0, nullptr);
    whole("three bytes", all.data(), 3, 0, nullptr);
    result("a region, too short", D3DDisassembleRegion(all.data(), all.size() - 1, 0, nullptr, 0, 1, &end, &text));
    result("places, too short", D3DGetTraceInstructionOffsets(all.data(), all.size() - 1, 0, 0, 0, nullptr, &end));
    result("places of nothing", D3DGetTraceInstructionOffsets(nullptr, 100, 0, 0, 0, nullptr, &end));
    all.push_back(0);
    whole("too long", all.data(), all.size(), 0, nullptr);
    all.pop_back(), all[4] ^= 1;
    whole("a wrong sum", all.data(), all.size(), 0, nullptr);
    result("places, a wrong sum", D3DGetTraceInstructionOffsets(all.data(), all.size(), 0, 0, 0, nullptr, &end));
}
