// stage cs
// models 5_0 5_1
// Structs that go on from another.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct A { float x; float get() { return x; } float both() { return get() + 1; } };
struct B : A { float y; float get() { return y; } float up() { return A::get() + get(); } };
struct C : B { float2 z; };
interface Shape { float area(); float scaled(float by); };
class Square : Shape { float s; float area() { return s * s; } float scaled(float by) { return area() * by; } };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; B b; b.x = f[i].x; b.y = f[i].y; PUT(float4(b.get(), b.both(), b.up(), b.x))
    A a = (A)b; PUT(float4(a.get(), a.both(), 0, 0)) C c = (C)f[i]; PUT(float4(c.x, c.y, c.z)) PUT(float4(c.get(), c.up(), c.both(), 0))
    Square q; q.s = f[i].z; PUT(float4(q.area(), q.scaled(2), 0, 0))
    C d = { 1, 2, 3, 4 }; PUT(float4(d.z, d.x, d.y)) b = (B)d; PUT(float4(b.x, b.y, 0, 0))
}
