/* Plays a graph through XAudio2 2.7, made by CoCreateInstance: noise 35 and
   36 (xa2graph.h), which the harness (xtask/src/sound/xaudio2.rs) looks for
   in the recording. Runs in OpOS only. */
// opos only: it is heard
// libs: ole32 uuid
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "../../../win/tests/c/helpers/xaudio2_7.h"
#include "xa2graph.h"

int main(void)
{
    program = "xa27play";
    IXAudio2 *engine = NULL;
    IXAudio2MasteringVoice *master = NULL;
    must("CoInitializeEx", CoInitializeEx(NULL, COINIT_MULTITHREADED));
    must("CoCreateInstance", CoCreateInstance(CLSID_XAudio2, NULL, CLSCTX_INPROC_SERVER, IID_IXAudio2, (void **)&engine));
    must("Initialize", engine->Initialize(0, XAUDIO2_ANY_PROCESSOR));
    must("CreateMasteringVoice", engine->CreateMasteringVoice(&master, 2, RATE));
    play(engine, master, 35);
    CoUninitialize();
    return 0;
}
