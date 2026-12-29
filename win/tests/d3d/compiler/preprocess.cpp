// The preprocessor alone: its text, its messages, macros and files.
// waits: 122
#include "include.h"

static void text(const char *what, const string &source, const D3D_SHADER_MACRO *macros = nullptr, ID3DInclude *files = nullptr, const char *name = "one.hlsl") {
    say("== %s", what);
    ID3DBlob *made = nullptr, *messages = nullptr;
    result("D3DPreprocess", D3DPreprocess(source.data(), source.size(), name, macros, files, &made, &messages));
    if (made) lines(made);
    if (messages) say("messages"), lines(messages, true);
}

int main() {
    text("plain", "float4 a;\n\n\n  float b ; // a remark\n/* one\ntwo */ int c;\n");
    text("nothing", "");
    text("no end", "float a");
    text("macros", "#define TWO(a, b) a ## b + #a\n#define ONE 1\nint x = TWO(ONE, 2) + ONE;\n#undef ONE\nONE\n");
    const D3D_SHADER_MACRO macros[] = {{"A", "1 + 2"}, {"B", nullptr}, {"C", ""}, {"D", "A"}, {nullptr, nullptr}};
    text("a program's macros", "A B C D __FILE__ __LINE__\n#ifdef B\nyes\n#endif\n", macros);
    const D3D_SHADER_MACRO again[] = {{"A", "1"}, {"A", "2"}, {nullptr, "3"}, {"E", "5"}, {nullptr, nullptr}};
    text("the same twice", "A E", again);
    const D3D_SHADER_MACRO odd[] = {{"F(x)", "x + 1"}, {"9", "1"}, {"", "2"}, {nullptr, nullptr}};
    text("strange names", "F(3) 9", odd);
    text("conditions", "#if 1 + 1 == 2 && defined(X) || !0\na\n#elif 1\nb\n#else\nc\n#endif\n#if 0\nd\n#endif\ne\n");
    text("pragmas and lines", "#pragma pack_matrix(row_major)\n#pragma warning(disable: 3206)\n#line 7 \"two.hlsl\"\na __LINE__ __FILE__\n#pragma whatever 1\nb\n");
    text("an error", "a\n#error something is wrong\nb\n");
    text("a warning at the end", "#if 1\na\n");
    text("no such directive", "#nonsense\na\n");
    text("strange bytes", string("a \x80\xff $ ` \0 b", 13));
    text("lines joined", "#define X a \\\n b\nX c\\\nd\n");
    text("without a name", "a\n#include \"none\"\n__FILE__\n#error x\n", nullptr, nullptr, "two.hlsl");
    text("a name with a folder", "#error x\n", nullptr, nullptr, "dir/sub\\two.hlsl");

    Files files;
    files.all = {{"a.h", "in a\n#include \"b.h\"\nafter b\n"}, {"b.h", "in b\n#include <c.h>\nafter c"}, {"c.h", "in c"}, {"dir/d.h", "in d\n#include \"a.h\"\n"}, {"loop.h", "#include \"loop.h\"\n"}, {"empty.h", ""}, {"wrong.h", "x\n#error in here\n"}, {"once.h", "#pragma once\nonce\n"}, {"open.h", "#if 1\n"}, {"long.h", "a\\"}};
    text("files", "before\n#include \"a.h\"\nafter\n", nullptr, &files);
    text("files in folders", "#include \"dir/d.h\"\n#include <c.h>\n", nullptr, &files);
    text("a name from a macro", "#define NAME \"c.h\"\n#include NAME\n", nullptr, &files);
    text("nothing in it", "a\n#include \"empty.h\"\nb\n", nullptr, &files);
    text("once", "#include \"once.h\"\n#include \"once.h\"\n", nullptr, &files);
    text("an error in one", "#include \"wrong.h\"\nb\n", nullptr, &files);
    text("a condition in one", "#include \"open.h\"\nb\n#endif\n", nullptr, &files);
    text("a line's end in one", "#include \"long.h\"\nb\n", nullptr, &files);
    text("one that is not there", "a\n#include \"none.h\"\nb\n", nullptr, &files);
    files.missing = E_ACCESSDENIED;
    text("one that is refused", "a\n#include <none.h>\nb\n#include \"c.h\"\n", nullptr, &files);
    text("nobody gives any", "a\n#include \"c.h\"\nb\n");
    text("a circle", "#include \"loop.h\"\n", nullptr, &files);

    say("== what is wrong");
    ID3DBlob *made = nullptr, *messages = nullptr;
    result("nothing", D3DPreprocess(nullptr, 5, "x", nullptr, nullptr, &made, &messages));
    result("nowhere", D3DPreprocess("a", 1, "x", nullptr, nullptr, nullptr, &messages));
    result("no messages", D3DPreprocess("#error x", 8, "x", nullptr, nullptr, &made, nullptr));
}
