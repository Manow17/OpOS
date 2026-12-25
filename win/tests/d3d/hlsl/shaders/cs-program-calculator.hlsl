// stage cs
// models 4_0 4_1 5_0 5_1
// A machine with a stack that runs a little program from a table.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const uint code[12] = { 0x101, 0x200, 0x300, 0x105, 0x400, 0x200, 0x103, 0x500, 0x300, 0x102, 0x400, 0x600 };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; int stack[4]; int top = 0, a = 0; for (uint z = 0; z < 4; z++) stack[z] = 0;
    [loop] for (uint pc = 0; pc < 12; pc++) {
        uint op = code[pc] >> 8, v = code[pc] & 0xff;
        [call] switch (op) {
            case 1: stack[top & 3] = v; top++; break; case 2: stack[top & 3] = i; top++; break; case 3: top--; stack[(top - 1) & 3] += stack[top & 3];
            break; case 4: top--; stack[(top - 1) & 3] *= stack[top & 3]; break; case 5: top--; stack[(top - 1) & 3] -= stack[top & 3]; break;
            default: a = stack[0]; break;
        }
    }
    PUT(int4(a, top, stack[1], stack[2]))
}
