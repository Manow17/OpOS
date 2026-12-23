// Prints what each operation of a shader gives at its edges on WARP, Windows's
// software GPU: the tables `gpu/shader/tests/warp.txt` holds. Opens no window
// and never uses the PC's card.
//
//   g++ -O1 -o arith.exe arith.cpp -ld3d11 -ld3dcompiler
//   arith.exe > ..\tests\warp.txt
//
// The compiler of HLSL has no way to ask for some instructions (the high half
// of a product, the bit fields), or swaps the sides of a minimum; there a
// shader with another instruction of the same shape is compiled and its number
// in the bytecode exchanged. One thread a group: with 64, WARP gives numbers
// made from doubles and to doubles their neighbour's sign.
#include <windows.h>
#include <d3d11.h>
#include <d3dcompiler.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <fcntl.h>
#include <io.h>
#include <math.h>
#include <string>
#include <vector>
typedef uint32_t u32; typedef uint64_t u64;
using std::string; using std::vector;

static ID3D11Device *dev; static ID3D11DeviceContext *ctx;
static void die(const char *what, HRESULT h) { fprintf(stderr, "%s: %08lx\n", what, (long)h); exit(1); }

static u32 f(float x) { u32 u; memcpy(&u, &x, 4); return u; }
static u64 d(double x) { u64 u; memcpy(&u, &x, 8); return u; }
static u64 seed = 0x0805;
static u64 rnd() { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; return seed * 0x2545F4914F6CDD1Dull; }

// The lists of inputs. An operation of two takes every pair of the edges, then
// the randoms in pairs; one of three every triple of the few, then the randoms.
struct List { const char *name; vector<u64> edges, few, random; };
static List F32 = {"f32"}, I32 = {"i32"}, F64 = {"f64"}, H16 = {"i32"};

static void lists() {
    F32.edges = {0, 0x80000000, 1, 0x807fffff, 0x007fffff, 0x00800000, 0x80800000, 0x00800001, f(1), f(-1), 0x3f7fffff, 0x3f800001, f(.5f), f(-.5f), 0x3effffff, f(1.5f), f(2.5f), f(-2.5f), f(3), f(-100.25f), 0x4affffff, 0x4b000001, 0x4effffff, f(2147483648.f), f(-2147483648.f), 0xcf000001, 0x4f7fffff, f(4294967296.f), f(1e-19f), f(1e19f), 0x7f7fffff, 0xff7fffff, 0x7f800000, 0xff800000, 0x7fc00000, 0xffa12345};
    F32.few = {0, 0x80000000, 0x007fffff, 0x80800000, f(1), 0xbf7fffff, 0x3f800001, f(3), 0x7f7fffff, 0x7f800000, 0xff800000, 0x7fc00000};
    for (int i = 0; i < 128; i++) F32.random.push_back((u32)rnd());
    for (int i = 0; i < 256; i++) F32.random.push_back(f((float)((double)(int64_t)rnd() / 9223372036854775808.0 * (i < 128 ? 8 : 400))));
    // Neighbours in the list whose product lies about the smallest normal number.
    for (int i = 0; i < 64; i++) { u32 e = 32 + rnd() % 64, m = rnd() & 0x7fffff; F32.random.push_back(e << 23 | m); F32.random.push_back((127 - e + rnd() % 3) << 23 | (0x800000 - (m >> 1) + rnd() % 3) % 0x800000); }
    F32.random.push_back(0x3f7ff800); F32.random.push_back(0x00800400); // 2^-126 (1 - 2^-26)
    F32.random.push_back(0x3f7ff000); F32.random.push_back(0x00800800); // 2^-126 (1 - 2^-24)
    I32.edges = {0, 1, 2, 3, 5, 7, 31, 32, 33, 63, 0x7f, 0x80, 0xffff, 0x10000, 0x12345678, 0x00ffffff, 0x01000001, 0x7ffffffe, 0x7fffffff, 0x80000000, 0x80000001, 0xedcba988, 0xffffff80, 0xfffffffe, 0xffffffff};
    I32.few = {0, 1, 4, 27, 28, 31, 32, 33, 0x12345678, 0x80000000, 0xfedcba98, 0xffffffff};
    for (int i = 0; i < 256; i++) I32.random.push_back((u32)rnd() >> (i % 4 == 3 ? rnd() % 32 : 0));
    F64.edges = {0, 1ull << 63, 1, 0x800fffffffffffffull, 0x0010000000000000ull, 0x8010000000000001ull, d(1), d(-1), 0x3fefffffffffffffull, 0x3ff0000000000001ull, d(.5), d(-2.5), d(3), d(1e-39), d(1.17549435082228750e-38), 0x380fffffe0000000ull, 0x380fffffefffffffull, 0x380ffffff0000000ull, d(1.00000005960464478), d(1.0000000596046449), 0x47efffffefffffffull, 0x47effffff0000000ull, d(2147483647.5), d(-2147483648.9), d(-2147483649.), d(4294967295.9), d(4294967296.), d(1e-160), d(1e200), 0x7fefffffffffffffull, 0x7ff0000000000000ull, 0xfff0000000000000ull, 0x7ff8000000000000ull, 0xfff4000000000001ull};
    F64.few = {0, 1ull << 63, 1, 0x8010000000000000ull, d(1), 0xbfefffffffffffffull, 0x3ff0000000000001ull, d(3), 0x7fefffffffffffffull, 0x7ff0000000000000ull, 0x7ff8000000000000ull};
    for (int i = 0; i < 64; i++) F64.random.push_back(rnd());
    for (int i = 0; i < 192; i++) F64.random.push_back(d((double)(int64_t)rnd() / 9223372036854775808.0 * pow(2, (double)(rnd() % 80) - 40)));
    for (u64 e : {0, 1, 0x3ff, 0x400, 0x401, 0x3555, 0x3bff, 0x3c00, 0x3c01, 0x7bff, 0x7c00, 0x7c01, 0x7e00, 0x8000, 0x8001, 0x83ff, 0x8400, 0xbc00, 0xfbff, 0xfc00, 0xfe00, 0x12343c00}) H16.edges.push_back(e);
}

static ID3D11Buffer *buffer(const void *data, u32 bytes, u32 bind, D3D11_USAGE use, u32 cpu, u32 stride) {
    D3D11_BUFFER_DESC b = {bytes, use, bind, cpu, stride ? (UINT)D3D11_RESOURCE_MISC_BUFFER_STRUCTURED : 0, stride};
    D3D11_SUBRESOURCE_DATA s = {data, 0, 0}; ID3D11Buffer *r;
    HRESULT h = dev->CreateBuffer(&b, data ? &s : 0, &r); if (h) die("CreateBuffer", h);
    return r;
}

// The sum a shader's container carries of its bytes from the 20th on: MD5's
// rounds with the length told in the last block's first and last words.
static void sum(u32 *file, u32 bytes) {
    static const int turn[4][4] = {{7, 12, 17, 22}, {5, 9, 14, 20}, {4, 11, 16, 23}, {6, 10, 15, 21}};
    const uint8_t *p = (uint8_t *)file + 20; u32 n = bytes - 20, rest = n % 64, s[4] = {0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476};
    vector<uint8_t> all(p, p + n - rest); uint8_t last[128] = {}; u32 bits = n * 8, end = bits >> 2 | 1, size = rest >= 56 ? 128 : 64;
    if (rest >= 56) { memcpy(last, p + n - rest, rest); last[rest] = 0x80; memcpy(last + 64, &bits, 4); }
    else { memcpy(last, &bits, 4); memcpy(last + 4, p + n - rest, rest); last[4 + rest] = 0x80; }
    memcpy(last + size - 4, &end, 4); all.insert(all.end(), last, last + size);
    for (size_t at = 0; at < all.size(); at += 64) {
        u32 w[16], v[4]; memcpy(w, &all[at], 64); memcpy(v, s, 16);
        for (int i = 0; i < 64; i++) {
            u32 b = v[1], c = v[2], e = v[3], g, k; int r = i / 16;
            if (r == 0) g = (b & c) | (~b & e), k = i; else if (r == 1) g = (e & b) | (~e & c), k = (5 * i + 1) % 16; else if (r == 2) g = b ^ c ^ e, k = (3 * i + 5) % 16; else g = c ^ (b | ~e), k = 7 * i % 16;
            u32 x = v[0] + g + (u32)(int64_t)floor(fabs(sin((double)(i + 1))) * 4294967296.0) + w[k]; int q = turn[r][i % 4];
            v[0] = e; v[3] = c; v[2] = b; v[1] = b + (x << q | x >> (32 - q));
        }
        for (int k = 0; k < 4; k++) s[k] += v[k];
    }
    memcpy(file + 1, s, 16);
}

// Exchanges the last instruction `from` for `to` (numbers of d3d11tokenizedprogramformat.h).
static void exchange(ID3DBlob *b, int from, int to) {
    u32 *w = (u32 *)b->GetBufferPointer(); u32 last = 0;
    for (u32 c = 0; c < w[7]; c++) {
        u32 at = w[8 + c] / 4; if (w[at] != MAKEFOURCC('S', 'H', 'E', 'X')) continue;
        for (u32 i = at + 4, end = at + 2 + w[at + 3]; i < end; i += (w[i] & 0x7ff) == 53 ? w[i + 1] : w[i] >> 24 & 0x7f)
            if ((int)(w[i] & 0x7ff) == from) last = i;
    }
    if (!last) die("exchange", from);
    w[last] = (w[last] & ~0x7ffu) | to;
    sum(w, b->GetBufferSize());
}

static vector<u32> dispatch(const string &body, const vector<u32> &in, u32 out_words, u32 threads, int from = 0, int to = 0) {
    ID3DBlob *b, *e = 0;
    HRESULT h = D3DCompile(body.c_str(), body.size(), 0, 0, 0, "main", "cs_5_0", D3DCOMPILE_IEEE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &b, &e);
    if (h) { fprintf(stderr, "%s\n%s\n", body.c_str(), e ? (char *)e->GetBufferPointer() : ""); die("D3DCompile", h); }
    if (from) exchange(b, from, to);
    if (getenv("DUMP")) { ID3DBlob *t; D3DDisassemble(b->GetBufferPointer(), b->GetBufferSize(), 0, 0, &t); fprintf(stderr, "%s\n", (char *)t->GetBufferPointer()); }
    ID3D11ComputeShader *cs; h = dev->CreateComputeShader(b->GetBufferPointer(), b->GetBufferSize(), 0, &cs); if (h) die("CreateComputeShader", h);
    ID3D11Buffer *ib = buffer(in.data(), in.size() * 4, D3D11_BIND_SHADER_RESOURCE, D3D11_USAGE_DEFAULT, 0, 4);
    vector<u32> zero(out_words, 0xcdcdcdcd);
    ID3D11Buffer *ob = buffer(zero.data(), out_words * 4, D3D11_BIND_UNORDERED_ACCESS, D3D11_USAGE_DEFAULT, 0, 4), *sb = buffer(0, out_words * 4, 0, D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ, 0);
    ID3D11ShaderResourceView *srv; ID3D11UnorderedAccessView *uav;
    if ((h = dev->CreateShaderResourceView(ib, 0, &srv))) die("SRV", h);
    if ((h = dev->CreateUnorderedAccessView(ob, 0, &uav))) die("UAV", h);
    ctx->CSSetShader(cs, 0, 0); ctx->CSSetShaderResources(0, 1, &srv); ctx->CSSetUnorderedAccessViews(0, 1, &uav, 0);
    ctx->Dispatch(threads, 1, 1); ctx->CopyResource(sb, ob);
    D3D11_MAPPED_SUBRESOURCE m; if ((h = ctx->Map(sb, 0, D3D11_MAP_READ, 0, &m))) die("Map", h);
    vector<u32> r((u32 *)m.pData, (u32 *)m.pData + out_words); ctx->Unmap(sb, 0);
    ib->Release(); ob->Release(); sb->Release(); srv->Release(); uav->Release(); cs->Release(); b->Release();
    return r;
}

// One operation: `code` sets r from x, y and z. Types: f, i, u, d and h (a half's bits).
static void op(const char *name, const char *types, const char *code, int from = 0, int to = 0) {
    int arity = strlen(types) - 1; const List *l[3];
    for (int k = 0; k < arity; k++) l[k] = types[k + 1] == 'f' ? &F32 : types[k + 1] == 'd' ? &F64 : types[k + 1] == 'h' ? &H16 : &I32;
    vector<vector<u64>> rows;
    if (arity == 1) { for (u64 a : l[0]->edges) rows.push_back({a}); for (u64 a : l[0]->random) rows.push_back({a}); }
    if (arity == 2) { for (u64 a : l[0]->edges) for (u64 b : l[1]->edges) rows.push_back({a, b}); u32 n = l[0]->random.size(); for (u32 i = 0; i < n; i++) rows.push_back({l[0]->random[i], l[1]->random[(i + 1) % n]}); }
    if (arity == 3) { for (u64 a : l[0]->few) for (u64 b : l[1]->few) for (u64 c : l[2]->few) rows.push_back({a, b, c}); u32 n = l[0]->random.size(); for (u32 i = 0; i < n; i++) rows.push_back({l[0]->random[i], l[1]->random[(i + 1) % n], l[2]->random[(i + 2) % n]}); }
    vector<u32> in; for (auto &r : rows) for (int k = 0; k < 4; k++) { u64 v = k < arity ? r[k] : 0; in.push_back((u32)v); in.push_back(v >> 32); }
    u32 words = types[0] == 'd' ? 2 : 1;
    string s = "StructuredBuffer<uint> I:register(t0);RWStructuredBuffer<uint> O:register(u0);[numthreads(1,1,1)]void main(uint3 q:SV_DispatchThreadID){uint n=q.x;if(n>=" + std::to_string(rows.size()) + ")return;";
    for (int k = 0; k < arity; k++) {
        char v = "xyz"[k], t = types[k + 1]; string at = "I[n<<3|" + std::to_string(2 * k) + "]", hi = "I[n<<3|" + std::to_string(2 * k + 1) + "]";
        s += t == 'f' ? string("float ") + v + "=asfloat(" + at + ");" : t == 'd' ? string("double ") + v + "=asdouble(" + at + "," + hi + ");" : string(t == 'i' ? "int " : "uint ") + v + "=" + at + ";";
    }
    char t = types[0]; s += t == 'f' ? "float r;" : t == 'd' ? "double r;" : t == 'b' ? "bool r;" : "uint r;"; s += code;
    s += t == 'f' ? "O[n]=asuint(r);}" : t == 'd' ? "uint lo,hi;asuint(r,lo,hi);O[n*2]=lo;O[n*2+1]=hi;}" : t == 'b' ? "O[n]=r?1:0;}" : "O[n]=r;}";
    vector<u32> r = dispatch(s, in, rows.size() * words, rows.size(), from, to);
    printf("op %s %s %u\n", name, types, (u32)rows.size());
    for (u32 i = 0; i < rows.size(); i++) { if (words == 2) printf("%08x", r[i * 2 + 1]); printf("%08x%c", r[i * words], i % 16 == 15 || i + 1 == rows.size() ? '\n' : ' '); }
}

static void print(const char *name, const vector<u64> &v) { printf("list %s %u\n", name, (u32)v.size()); for (u32 i = 0; i < v.size(); i++) printf("%llx%c", (unsigned long long)v[i], i % 16 == 15 || i + 1 == v.size() ? '\n' : ' '); }

int main() {
    _setmode(1, _O_BINARY);
    D3D_FEATURE_LEVEL level; HRESULT h = D3D11CreateDevice(0, D3D_DRIVER_TYPE_WARP, 0, 0, 0, 0, 7, &dev, &level, &ctx); if (h) die("D3D11CreateDevice", h);
    lists();
    print("f32.edges", F32.edges); print("f32.few", F32.few); print("f32.random", F32.random);
    print("i32.edges", I32.edges); print("i32.few", I32.few); print("i32.random", I32.random);
    print("f64.edges", F64.edges); print("f64.few", F64.few); print("f64.random", F64.random); print("half.edges", H16.edges);
    op("neg", "ff", "r=-x;"); op("abs", "ff", "r=abs(x);"); op("sqrt", "ff", "r=sqrt(x);"); op("rsqrt", "ff", "r=rsqrt(x);"); op("rcp", "ff", "r=rcp(x);");
    op("exp2", "ff", "r=exp2(x);"); op("log2", "ff", "r=log2(x);"); op("sin", "ff", "r=sin(x);"); op("cos", "ff", "r=cos(x);");
    op("fract", "ff", "r=frac(x);"); op("floor", "ff", "r=floor(x);"); op("ceil", "ff", "r=ceil(x);"); op("trunc", "ff", "r=trunc(x);"); op("round_even", "ff", "r=round(x);"); op("saturate", "ff", "r=saturate(x);");
    op("add", "fff", "r=x+y;"); op("sub", "fff", "r=x-y;"); op("mul", "fff", "r=x*y;"); op("div", "fff", "r=x/y;"); op("min", "fff", "r=x/y;", 14, 51); op("max", "fff", "r=x/y;", 14, 52); op("mad", "ffff", "r=mad(x,y,z);");
    op("eq", "bff", "r=x==y;"); op("ne", "bff", "r=x!=y;"); op("lt", "bff", "r=x<y;"); op("le", "bff", "r=x<=y;");
    op("neg", "ii", "r=-x;"); op("abs", "ii", "r=abs(x);"); op("not", "ii", "r=~x;"); op("count_bits", "iu", "r=countbits(x);"); op("reverse_bits", "iu", "r=reversebits(x);");
    op("first_low", "iu", "r=firstbitlow(x);"); op("first_high", "iu", "uint t=firstbithigh(x);r=t==~0u?t:31-t;"); op("first_high_signed", "ii", "uint t=firstbithigh(x);r=t==~0u?t:31-t;");
    op("add", "iii", "r=x+y;"); op("sub", "iii", "r=x-y;"); op("mul", "iii", "r=x*y;"); op("div_u", "iuu", "r=x/y;"); op("rem_u", "iuu", "r=x%y;");
    op("mul_high_u", "iuu", "r=x/y;", 78, 81); op("mul_high", "iii", "r=(uint)x/(uint)y;", 78, 38);
    op("min", "iii", "r=min(x,y);"); op("max", "iii", "r=max(x,y);"); op("min_u", "iuu", "r=min(x,y);"); op("max_u", "iuu", "r=max(x,y);");
    op("and", "iuu", "r=x&y;"); op("or", "iuu", "r=x|y;"); op("xor", "iuu", "r=x^y;"); op("shl", "iuu", "r=x<<y;"); op("shr", "iiu", "r=x>>y;"); op("shr_u", "iuu", "r=x>>y;");
    op("eq", "bii", "r=x==y;"); op("ne", "bii", "r=x!=y;"); op("lt", "bii", "r=x<y;"); op("le", "bii", "r=x<=y;"); op("lt_u", "buu", "r=x<y;"); op("le_u", "buu", "r=x<=y;");
    op("mad", "iiii", "r=mad(x,y,z);");
    op("bits_u", "iiii", "r=mad(z,y,x);", 35, 138); op("bits", "iiii", "r=mad(z,y,x);", 35, 139);
    op("float_to_int", "if", "r=(int)x;"); op("float_to_uint", "if", "r=(uint)x;"); op("int_to_float", "fi", "r=(float)x;"); op("uint_to_float", "fu", "r=(float)x;");
    op("half_to_float", "fh", "r=f16tof32(x);"); op("float_to_half", "if", "r=f32tof16(x);");
    op("neg", "dd", "r=-x;"); op("abs", "dd", "r=abs(x);"); op("rcp", "dd", "r=rcp(x);");
    op("add", "ddd", "r=x+y;"); op("sub", "ddd", "r=x-y;"); op("mul", "ddd", "r=x*y;"); op("div", "ddd", "r=x/y;"); op("min", "ddd", "r=x/y;", 210, 193); op("max", "ddd", "r=x/y;", 210, 192); op("fma", "dddd", "r=fma(x,y,z);");
    op("eq", "bdd", "r=x==y;"); op("ne", "bdd", "r=x!=y;"); op("lt", "bdd", "r=x<y;"); op("le", "bdd", "r=x<=y;");
    op("widen", "df", "r=x;"); op("narrow", "fd", "r=(float)x;"); op("float_to_int", "id", "r=(int)x;"); op("float_to_uint", "id", "r=(uint)x;"); op("int_to_float", "di", "r=x;"); op("uint_to_float", "du", "r=x;");
}
