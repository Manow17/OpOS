float4 p_color(Color i) : SV_Target { return i.c; }
float4 p_flat(float4 at : SV_Position, nointerpolation float4 c : A) : SV_Target { return c; }
float4 p_const() : SV_Target { return reals(4); }
uint4 p_const_i() : SV_Target { return uint4(word(4), word(5), word(6), word(7)); }

float4 p_ramp(Uv i) : SV_Target {
    float low = real(4), high = real(5);
    return float4(i.uv, 1 - i.uv.x, i.uv.x * i.uv.y) * (high - low) + low;
}
uint4 p_ramp_i(Uv i) : SV_Target {
    uint2 p = pixel(i.at);
    uint first = word(6), step = word(7);
    return uint4(p.x * step + first, p.y * step + first, first - (p.x + p.y) * step, p.x ^ p.y);
}

float4 p_face(Color i, bool front : SV_IsFrontFace) : SV_Target { return float4(i.c.rgb * (front ? 1 : 0.25), 1); }
float4 p_primitive(Color i, uint id : SV_PrimitiveID) : SV_Target {
    id++;
    return float4(bits(id, 0, 1), bits(id, 1, 2), bits(id, 3, 2), 1);
}

float4 p_ways(Ways i) : SV_Target {
    float2 v = i.plain_each;
    switch (word(4)) {
    case 0: v = i.flat_; break;
    case 1: v = i.smooth; break;
    case 2: v = i.plain; break;
    case 3: v = i.centre; break;
    case 4: v = i.plain_centre; break;
    case 5: v = i.each; break;
    }
    return float4(v, 0.25, 1);
}

float4 p_position(float4 at : SV_Position) : SV_Target { return float4(at.xy / 64, at.z, at.w * 0.25); }
float4 p_layer(Layered i) : SV_Target { return float4(i.uv, bits(i.n, 0, 2), 1); }
float4 p_viewport(Ported i) : SV_Target { return float4(i.uv, bits(i.n, 0, 2), 1); }

float4 p_depth(Uv i, out float depth : SV_Depth) : SV_Target {
    depth = 1 - i.uv.x;
    return reals(4);
}
float4 p_discard(Uv i) : SV_Target {
    int2 p = pixel(i.at);
    if ((p.x ^ p.y) & 2) discard;
    return reals(4);
}

RWByteAddressBuffer counted : register(u48);
float4 p_count() : SV_Target {
    counted.InterlockedAdd(0, 1);
    return reals(4);
}
[earlydepthstencil] float4 p_count_early() : SV_Target {
    counted.InterlockedAdd(0, 1);
    return reals(4);
}

struct Two { float4 a : SV_Target0; float4 b : SV_Target1; };
Two p_two() {
    Two o = {reals(4), reals(8)};
    return o;
}

struct Eight {
    float4 a : SV_Target0;
    float4 b : SV_Target1;
    uint c : SV_Target2;
    float4 e : SV_Target4;
    float f : SV_Target5;
    int4 g : SV_Target6;
    float2 h : SV_Target7;
};
Eight p_eight(Uv i) {
    int2 p = pixel(i.at);
    float u = i.uv.x, v = i.uv.y;
    Eight o = {float4(u, v, 0, 1), float4(v, u, 1, 1), p.x * p.y, float4(1 - u, 0, v, 1), u * 2 - 1, int4(-p.x, p.y, p.x, p.x * p.y), float2(1 - v, 1 - u)};
    return o;
}

float4 p_each_sample(Uv i, uint s : SV_SampleIndex) : SV_Target { return float4(bits(s, 0, 1), bits(s, 1, 1), bits(s, 2, 1), 1); }
float4 p_covered(Color i, uint s : SV_Coverage) : SV_Target { return float4(bits(s, 0, 3), bits(s, 3, 3), bits(s, 6, 2), 1); }
float4 p_covers(Uv i, out uint mask : SV_Coverage) : SV_Target {
    mask = word(8) >> (pixel(i.at).x & 7);
    return reals(4);
}
// How alpha becomes coverage is Direct3D 11's makers' to choose, and WARP
// scatters it. The layer's rule, written out: the first round(alpha * samples)
// samples. The pipeline this is drawn with has no alpha to coverage; the root
// word 9 has its samples.
float4 p_fades(Uv i, out uint mask : SV_Coverage) : SV_Target {
    mask = (1u << uint(i.uv.x * word(9) + 0.5)) - 1;
    return float4(reals(4).rgb, i.uv.x);
}

float4 p_slopes(Uv i) : SV_Target {
    float s = i.uv.x * i.uv.x + i.uv.y * i.uv.y;
    float2 coarse = float2(ddx_coarse(s), ddy_coarse(s)), fine = float2(ddx_fine(s), ddy_fine(s));
    return float4((i.uv.x < 0.5 ? coarse : fine) * 16, 0, 1);
}
float4 p_alive(Uv i) : SV_Target { return float4(1, i.uv.x, 0, 1); }

float4 p_flow(Uv i) : SV_Target {
    uint2 p = pixel(i.at);
    uint n = p.y * 32 + p.x, steps = 0, odd = 0;
    if (n == 0) return float4(1, 0, 1, 1);
    [loop] for (; n != 1; steps++) {
        if (n & 1) { n = n * 3 + 1; odd++; }
        else n >>= 1;
    }
    return float4(bits(steps, 0, 7), bits(odd, 0, 6), steps < 64 ? 0.25 : 0.75, 1);
}
float4 p_mandelbrot(Uv i) : SV_Target {
    precise float2 c = float2(pixel(i.at)) * 0.0390625, z = 0;
    c += float2(-2, -1.25);
    uint n = 0;
    [loop] while (n < 31) {
        precise float a = z.x * z.x, b = z.y * z.y, ab = z.x * z.y, far = a + b;
        if (far > 4) break;
        precise float2 next = float2(a - b, ab + ab);
        z = next + c;
        n++;
    }
    return float4(bits(n, 0, 5), bits(n, 0, 3), bits(n, 2, 3), 1);
}

Texture2DArray<float4> flat_f : register(t0);
Texture2DArray<uint4> flat_u : register(t0);
Texture2DArray<int4> flat_s : register(t0);
int4 shown(float4 at) {
    int2 p = pixel(at) >> word(8);
    return int4(p, word(9), word(6));
}
float4 p_show(Uv i) : SV_Target { return swizzled(0, flat_f.Load(shown(i.at))) * real(7); }
float4 p_show_u(Uv i) : SV_Target { return float4(swizzled_u(0, flat_u.Load(shown(i.at)))) * real(7); }
float4 p_show_s(Uv i) : SV_Target { return float4(flat_s.Load(shown(i.at))) * real(7); }

Texture2DMS<float4> several : register(t0);
float4 p_show_sample(Uv i) : SV_Target { return several.Load(pixel(i.at), word(6)); }

float2 spot(Uv i) { return i.uv * float2(real(4), real(5)) + float2(real(6), real(7)); }
Texture2D<float4> tex : register(t0);
float4 p_tex(Uv i) : SV_Target { return swizzled(0, tex.Sample(sampler0, spot(i))); }
float4 p_lods(Uv i) : SV_Target {
    float2 at = spot(i);
    float4 v[4] = {tex.Sample(sampler0, at), tex.SampleBias(sampler0, at, real(9)), tex.SampleLevel(sampler0, at, real(9)),
        tex.SampleGrad(sampler0, at, float2(real(10), 0), float2(0, real(11)))};
    return v[word(8)];
}
float4 p_offset(Uv i) : SV_Target { return tex.Sample(sampler0, spot(i), int2(3, -2)); }
float4 p_less(Uv i) : SV_Target {
    return float4(tex.SampleCmp(comparing, spot(i), real(8)), tex.SampleCmpLevelZero(comparing, spot(i), real(8)), 0.25, 1);
}
float4 p_gather(Uv i) : SV_Target {
    float2 at = spot(i);
    float4 v[4] = {tex.GatherRed(sampler0, at, int2(1, -2)), tex.GatherGreen(sampler0, at, int2(1, -2)),
        tex.GatherBlue(sampler0, at, int2(1, -2)), tex.GatherAlpha(sampler0, at, int2(1, -2))};
    return v[word(8)];
}
float4 p_gather_less(Uv i) : SV_Target { return tex.GatherCmp(comparing, spot(i), real(8)); }
float4 p_lod_of(Uv i) : SV_Target {
    float2 at = spot(i);
    return float4(tex.CalculateLevelOfDetail(sampler0, at) * 0.125, tex.CalculateLevelOfDetailUnclamped(sampler0, at) * 0.125 + 0.5, 0.25, 1);
}

TextureCubeArray<float4> cubes : register(t0);
float4 p_cube(Uv i) : SV_Target {
    float s = i.uv.x * 3 - 1.5, t = i.uv.y * 3 - 1.5;
    float3 to[6] = {float3(1, -t, -s), float3(-1, -t, s), float3(s, 1, t), float3(s, -1, -t), float3(s, -t, 1), float3(-s, -t, -1)};
    return cubes.SampleLevel(sampler0, float4(to[word(8)], real(9)), real(10));
}
Texture3D<float4> volume : register(t0);
float4 p_volume(Uv i) : SV_Target { return volume.SampleLevel(sampler0, float3(spot(i), real(8)), real(9)); }
Texture1DArray<float4> lines_ : register(t0);
float4 p_line(Uv i) : SV_Target { return lines_.Sample(sampler0, float2(i.uv.x, i.uv.y * real(8) - 0.5)); }
float4 p_array(Uv i) : SV_Target { return flat_f.Sample(sampler0, float3(spot(i), real(8))); }

Texture1DArray<float4> size0 : register(t0);
Texture2DArray<float4> size1 : register(t1);
Texture3D<float4> size2 : register(t2);
TextureCubeArray<float4> size3 : register(t3);
Buffer<float4> size4 : register(t4);
ByteAddressBuffer size5 : register(t5);
float4 p_sizes(Uv i) : SV_Target {
    uint4 v = 0;
    uint mip = word(9);
    switch (word(8)) {
    case 0: v.y = 1; size0.GetDimensions(mip, v.x, v.z, v.w); break;
    case 1: size1.GetDimensions(mip, v.x, v.y, v.z, v.w); break;
    case 2: size2.GetDimensions(mip, v.x, v.y, v.z, v.w); break;
    case 3: size3.GetDimensions(mip, v.x, v.y, v.z, v.w); break;
    case 4: size4.GetDimensions(v.x); break;
    case 5: size5.GetDimensions(v.x); break;
    }
    return float4(v) / 64;
}

Texture1D<float4> none0 : register(t0);
Texture2D<float4> none1 : register(t1);
Texture3D<float4> none2 : register(t2);
TextureCube<float4> none3 : register(t3);
float4 p_nothing(Uv i) : SV_Target {
    float4 v = float4(0.25, i.uv, 1);
    v += none0.SampleLevel(sampler0, i.uv.x, 0) + none0.Load(0);
    v += none1.SampleLevel(sampler0, i.uv, 0) + none1.Load(0);
    v += none2.SampleLevel(sampler0, float3(i.uv, 0), 0) + none2.Load(0);
    return v + none3.SampleLevel(sampler0, float3(i.uv, 0), 0);
}

uint element(float4 at) { return pixel(at).y * word(6) + pixel(at).x; }
Buffer<float4> texels_f : register(t0);
Buffer<uint4> texels_u : register(t0);
Buffer<int4> texels_s : register(t0);
ByteAddressBuffer raw : register(t0);
float4 p_texels(Uv i) : SV_Target { return texels_f.Load(element(i.at)) * real(7); }
float4 p_texels_u(Uv i) : SV_Target { return float4(texels_u.Load(element(i.at))) * real(7); }
float4 p_texels_s(Uv i) : SV_Target { return float4(texels_s.Load(element(i.at))) * real(7); }
float4 p_words(Uv i) : SV_Target {
    uint w = raw.Load(element(i.at) * 4);
    return float4(bits(w, 0, 8), bits(w, 8, 8), bits(w, 16, 8), bits(w, 24, 8));
}

Texture2D<float4> one1 : register(t1);
Texture2D<float4> one2 : register(t2);
Texture2D<float4> one3 : register(t3);
SamplerState sampler1 : register(s1);
float4 through(uint n, SamplerState s, float2 at) {
    switch (n) {
    case 0: return tex.SampleLevel(s, at, 0);
    case 1: return one1.SampleLevel(s, at, 0);
    case 2: return one2.SampleLevel(s, at, 0);
    default: return one3.SampleLevel(s, at, 0);
    }
}
float4 p_varies(Uv i) : SV_Target {
    uint2 p = uint2(pixel(i.at)) >> 2;
    uint n = p.x + p.y & 3;
    float2 at = float2(i.uv.x * 3, i.uv.y);
    if (p.y & 1) return through(n, sampler1, at);
    return through(n, sampler0, at);
}
Texture2D<float4> second : register(t64);
float4 p_tables(Uv i) : SV_Target { return (tex.Load(int3(pixel(i.at), 0)) + second.Load(int3(pixel(i.at), 0))) * 0.5; }

RWTexture2D<unorm float4> written : register(u1);
float4 p_writes(Uv i) : SV_Target {
    written[pixel(i.at).yx] = float4(i.uv, 0.5, 1);
    return float4(i.uv.y, 0.5, i.uv.x, 1);
}

// ------------------------------------------------------- arithmetic ----

float4 p_floats(Uv i) : SV_Target {
    int2 p = pixel(i.at);
    precise float a = p.x * 0.375 - 2.25, b = p.x * 0.5 - 3.5, c = p.x * 0.375 + 0.25, v = 0;
    switch (p.y) {
    case 0: v = -a; break;
    case 1: v = abs(a); break;
    case 2: v = sqrt(c); break;
    case 3: v = rsqrt(c); break;
    case 4: v = rcp(b); break;
    case 5: v = exp2(a); break;
    case 6: v = log2(c); break;
    case 7: v = sin(a); break;
    case 8: v = cos(a); break;
    case 9: v = frac(a); break;
    case 10: v = floor(a); break;
    case 11: v = ceil(a); break;
    case 12: v = trunc(a); break;
    case 13: v = round(b); break;
    case 14: v = saturate(a); break;
    case 15: v = a + b; break;
    case 16: v = a - b; break;
    case 17: v = a * b; break;
    case 18: v = b == 0 ? 0 : b * asfloat(0x7f800000); break; // 0 times anything is 0
    case 19: v = a / c; break;
    case 20: v = min(a, b); break;
    case 21: v = max(a, b); break;
    case 22: v = a * b + c; break;
    case 23: v = a * b + c; break; // these numbers are too short to be rounded
    case 24: v = f16tof32(uint(p.x * 0x0911)); break;
    case 25: v = float(p.x - 8); break;
    case 26: v = float(uint(p.x - 8)); break;
    case 27: v = a < b ? a : c; break;
    }
    return float4(v, 0, 0, 1);
}

// The upper half of 32 x 32 bits, which HLSL has no word for.
uint high(uint a, uint b) {
    uint al = a & 0xffff, ah = a >> 16, bl = b & 0xffff, bh = b >> 16;
    uint low = al * bl, m = ah * bl + (low >> 16), n = al * bh + (m & 0xffff);
    return ah * bh + (m >> 16) + (n >> 16);
}
uint high_s(int a, int b) { return high(a, b) - (a < 0 ? uint(b) : 0) - (b < 0 ? uint(a) : 0); }
uint from_top(uint found) { return found == 0xffffffff ? found : 31 - found; }
uint bitfield(uint v, uint first, uint width) { return v >> first & (1u << width) - 1; }
uint4 p_whole(Uv i) : SV_Target {
    uint2 p = pixel(i.at);
    uint x = p.x, a = x * 0x01234567 + (x << 29), b = x * 3 - 20;
    int sa = a, sb = b;
    precise float fa = x * 0.75 - 4.5, fb = x * 0.5 - 3.0, far = x * 6.0e8 - 4.5e9;
    uint first = x & 15, field = first + 9 > 32 ? a >> first : bitfield(a, first, 9);
    switch (p.y) {
    case 0: return uint4(~a, countbits(a), firstbitlow(a), from_top(firstbithigh(a)));
    case 1: return uint4(from_top(firstbithigh(sa)), reversebits(a), -a, abs(sa));
    case 2: return uint4(a + b, a - b, a * b, high_s(a, b));
    case 3: return uint4(high(a, b), a / b, a % b, sa / sb);
    case 4: return uint4(sa % sb, min(sa, sb), max(sa, sb), min(a, b));
    case 5: return uint4(max(a, b), a & b, a | b, a ^ b);
    case 6: return uint4(a << (b & 31), sa >> (b & 31), a >> (b & 31), 0xffffffff);
    case 7: return uint4(field, uint(int(field << 23) >> 23), a * b + x,
        (fa == fb ? 1 : 0) | (fa != fb ? 2 : 0) | (fa < fb ? 4 : 0) | (fa <= fb ? 8 : 0));
    case 8: return uint4((x == b ? 1 : 0) | (x != b ? 2 : 0) | (int(x) < sb ? 4 : 0) | (int(x) <= sb ? 8 : 0) | (x < b ? 16 : 0) | (x <= b ? 32 : 0),
        int(fa), uint(fa), int(far));
    case 9: return uint4(uint(far), f32tof16(fa), asuint(fa), fa < fb ? 0xffffffff : 0);
    default: return uint4((fa < fb) != (sb < int(x)) ? a : x, x, p.y, b);
    }
}

// 64-bit whole numbers, which HLSL lacks: low word, high word.
uint2 long_(int v) { return uint2(v, v >> 31); }
uint2 plus(uint2 a, uint2 b) {
    uint low = a.x + b.x;
    return uint2(low, a.y + b.y + (low < a.x ? 1 : 0));
}
uint2 minus(uint2 a) { return plus(~a, uint2(1, 0)); }
uint2 times(uint2 a, uint2 b) { return uint2(a.x * b.x, high(a.x, b.x) + a.x * b.y + a.y * b.x); }
uint4 p_wide(Uv i) : SV_Target {
    uint2 p = pixel(i.at);
    uint x = p.x, a = x * 0x01234567 + (x << 28);
    int b = int(x) - 7;
    precise float fa = x * 0.375 - 2.25, fb = x * 0.25 + 0.25;
    precise double da = fa, db = fb, third = 1.0L / 3.0L;
    uint2 la = long_(a), lb = long_(b), ua = uint2(a, 0);
    uint2 sum = plus(la, uint2(0, a << 5));
    precise double d[4];
    switch (p.y) {
    case 0: d[0] = da + third; d[1] = da - db; d[2] = da * third; d[3] = da / db; break;
    case 1: d[0] = min(da, db); d[1] = max(da, db); d[2] = -da; d[3] = abs(da); break;
    case 2: d[0] = 1.0L / db; d[1] = fma(da, db, third); d[2] = double(b); d[3] = double(a); break;
    case 3: return uint4(int(da), uint(da), da < db ? 0xffffffff : 0, da == db ? 0xffffffff : 0);
    case 4: return uint4(sum, plus(lb, minus(ua)));
    case 5: return uint4(times(la, lb), times(ua, ua));
    case 6: return uint4(int(sum.y) >> 5, int(sum.y) >> 31, sum.y >> 5, 0);
    case 7: return uint4(sum ^ ua, int(a) < b ? la : lb);
    default: return uint4(~ua, minus(lb));
    }
    return uint4(asuint(float(d[0])), asuint(float(d[1])), asuint(float(d[2])), asuint(float(d[3])));
}
