// The preprocessor's mistakes: after which there is a text all the same, how
// it goes on then, and what D3DCompile says of the same source.
// waits: 122
#include "include.h"

int main() {
    const char *all[] = {
        // #define and #undef
        "#define\nb", "#define 1\nb", "#define f(\nb", "#define f()\nb f()", "#define f(a,a) a\nb f(1, 2)", "#define f(a,b,a,a) a b\nc f(1, 2, 3, 4)", "#define f(a b) a\nb f(1)", "#define f(...) a\nb", "#define defined\nb", "#undef\nb", "#undef a b\nc",
        // Calls
        "#define f(a,b) a b\nf(1) c", "#define f(a) a\nx f() c", "#define f(a) a\nf(1, 2) c", "#define f(a) a\nf(1\nc",
        // Conditions
        "#if\na\n#endif\nb", "#if 1 +\na\n#endif\nb", "#if 1 2\na\n#endif\nb", "#if 1 / 0\na\n#endif\nb", "#if 1 % 1\na\n#endif\nb", "#if \"a\"\na\n#endif\nb", "#if 1.5\na\n#endif\nb", "#define f(x) x\n#if f\na\n#endif\nb",
        "#ifdef\na\n#endif\nb", "#ifdef a b\na\n#endif\nb", "#if 1 ? 0 ? 5 : 0 : 7\na\n#endif\nb", "#if 4294967296\na\n#endif\nb", "#if 0 && 1 / 0\na\n#endif\nb", "#if 1 ? 2 )\na\n#endif\nb",
        "#elif 1\nb", "#elif 1 2\nb", "#else\nb", "#else x\nb", "#elif\nb", "#endif\nb", "#if 1\na\n#else\nb\n#else\nc\n#endif\nd", "#if 1\na\n#else\nb\n#elif 1\nc\n#endif\nd", "#if 0\na\n#else\nb\n#elif 1\nc\n#endif\nd",
        // Other lines
        "a\n  # 1\nb", "#line x\nb", "#line\nb", "#foo\nb", "#pragma foo\nb",
        // Texts without an end
        "a /* b\n", "a 'b\nc",
    };
    for (const char *source : all) {
        say("== %s", source);
        const size_t size = strlen(source);
        ID3DBlob *made = nullptr, *messages = nullptr;
        result("D3DPreprocess", D3DPreprocess(source, size, "one.hlsl", nullptr, nullptr, &made, &messages));
        if (made) lines(made);
        if (messages) say("messages"), lines(messages, true);
    }
}
