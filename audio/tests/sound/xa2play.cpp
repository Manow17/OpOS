/* Plays a graph through XAudio2 2.9 or 2.8, which the harness
   (xtask/src/sound/xaudio2.rs) looks for in the recording. Runs in OpOS
   only.

     xa2play 9     noise 31 and 32 (xa2graph.h) through xaudio2_9.dll
     xa2play 8     noise 33 and 34 through xaudio2_8.dll */
// opos only: it is heard
// libs: ole32
#include "../../../win/tests/c/helpers/xa2.h"
#include "xa2graph.h"

int main(int argc, char **argv)
{
    program = "xa2play";
    bool older = argc > 1 && argv[1][0] == '8';
    Library dll = library(older ? "xaudio2_8.dll" : "xaudio2_9.dll");
    IXAudio2 *engine = NULL;
    IXAudio2MasteringVoice *master = NULL;
    must("XAudio2Create", dll.create(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR));
    must("CreateMasteringVoice", engine->CreateMasteringVoice(&master, 2, RATE));
    play(engine, master, older ? 33 : 31);
    return 0;
}
