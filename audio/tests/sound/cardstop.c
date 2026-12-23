/* Has the mixer close the sound card at once, by choosing the null output,
   which the harness's machines offer beside the card. When the card stops
   the mixer writes how many periods were missed and by whose fault; by
   itself it stops only after ten seconds of silence. Runs in OpOS only. */
// opos only: it chooses the output
#include "helpers/audiodev.h"
#include <stdio.h>

int main(void)
{
    static Outputs all;
    if (!audio_open() || audio_ask(OUTPUTS, NULL, 0, &all, sizeof all) != 0) {
        printf("cardstop: the kernel has no audio devices\n");
        return 1;
    }
    for (UINT32 i = 0; i < all.count; i++)
        if (all.outputs[i].kind == 0)
            return audio_ask(SET_OUTPUT, &all.outputs[i].id, sizeof(UINT32), NULL, 0) != 0;
    printf("cardstop: there is no null output\n");
    return 1;
}
