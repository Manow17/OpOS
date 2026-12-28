// All that reflection and disassembly say of the older profiles' shaders.
// waits: 122
// shader: simple ps_4_1
// shader: corners vs_4_0
// shader: edges gs_4_0
// shader: old ps_4_0_level_9_1
// shader: older vs_4_0_level_9_3
#include "reflect.h"
#include <shaders.h>

int main() {
    ALL(simple), ALL(corners), ALL(edges), ALL(old), ALL(older);
    LISTING(simple), LISTING(corners), LISTING(edges);
}
