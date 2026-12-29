// Files a program gives a compiler itself, and what it is asked.
#pragma once
#include "compiler.h"
#include <map>

struct Files : ID3DInclude {
    std::map<string, string> all;
    std::map<const void *, string> open;
    // The next file that is asked for and not there has this code.
    HRESULT missing = E_FAIL;

    HRESULT __stdcall Open(D3D_INCLUDE_TYPE type, LPCSTR name, LPCVOID parent, LPCVOID *data, UINT *size) override {
        say("  open %s \"%s\" from %s", type == D3D_INCLUDE_LOCAL ? "local" : type == D3D_INCLUDE_SYSTEM ? "system" : "?", name, parent ? open.count(parent) ? open[parent].c_str() : "?" : "nothing");
        if (!all.count(name)) return missing;
        // The compiler may not count on a 0 behind it.
        const string &text = all[name];
        char *copy = (char *)malloc(text.size() + 1);
        memcpy(copy, text.data(), text.size());
        copy[text.size()] = '%';
        open[copy] = name;
        *data = copy, *size = UINT(text.size());
        return S_OK;
    }
    HRESULT __stdcall Close(LPCVOID data) override {
        say("  close %s", open.count(data) ? open[data].c_str() : "?");
        open.erase(data);
        return S_OK;
    }
};
