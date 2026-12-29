// All that reflection and disassembly say of shaders of 5.1.
// waits: 122
// shader: spaces ps_5_1
// shader: group cs_5_1
#include "reflect.h"
#include <shaders.h>

int main() {
    ALL(spaces), ALL(group);
    LISTING(spaces), LISTING(group);
}
