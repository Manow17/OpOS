// Lines of letters: what many descriptions give, one letter each.
#pragma once
#include "../../helpers/eleven.h"
#include <initializer_list>

namespace grid {

inline char letter(HRESULT code) {
    switch (code) {
    case S_OK: return '+';
    case S_FALSE: return 'o'; // good, but nothing was asked for
    case E_INVALIDARG: return '-';
    case E_OUTOFMEMORY: return 'M';
    case E_FAIL: return 'F';
    case E_NOTIMPL: return 'N';
    case DXGI_ERROR_UNSUPPORTED: return 'U';
    case DXGI_ERROR_INVALID_CALL: return 'C';
    default: return '?';
    }
}

// A line that is said when it ends.
struct Line {
    char text[1100] = "";
    int at = 0;
    Line(const char *how, ...) {
        va_list args;
        va_start(args, how);
        at = vsprintf_s(text, how, args);
        va_end(args);
    }
    void add(char c) { text[at++] = c, text[at] = 0; }
    void add(HRESULT code) { add(letter(code)); }
    ~Line() { say("%s", text); }
};

inline void drop(IUnknown *object) {
    if (object) object->Release();
}

} // namespace grid

using grid::Line;
