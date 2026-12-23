/* XAudio2 2.9: a program ends while its engine runs, and lets go of the engine
   only as its DLLs are detached, as one kept in a DLL's static object is. The
   mixing thread is gone by then, once in the middle of a pass. The process has
   to end all the same. The program starts itself for each case. */
// toolchains: mt md mingw-msvcrt mingw-ucrt
// libs: ole32
#include "helpers/xa2.h"

static IXAudio2 *engine;

static void let_go(void)
{
    engine->Release();
}

/* Its first pass never ends. */
struct Sleeper : IXAudio2EngineCallback {
    HANDLE inside;
    Sleeper() : inside(CreateEventA(NULL, FALSE, FALSE, NULL)) {}
    CALL(void, OnProcessingPassStart)()
    {
        SetEvent(inside);
        Sleep(INFINITE);
    }
    CALL(void, OnProcessingPassEnd)() {}
    CALL(void, OnCriticalError)(HRESULT) {}
};

/* The process that ends: its exit code is 7 if all went well. */
static int end(bool in_a_pass)
{
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(library("xaudio2_9.dll").create(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR))) return 1;
    engine->StopEngine();
    if (!silent_master(engine, 2, 48000)) return 0;
    WAVEFORMATEX f = pcm(2, 48000, 16);
    IXAudio2SourceVoice *voice = NULL;
    engine->CreateSourceVoice(&voice, &f);
    /* Loaded after XAudio2's DLL and so detached before it, like a DLL that
       is linked with it. */
    typedef void (*Call)(void (*)(void));
    Call call = (Call)(void *)entry(LoadLibraryA("atdetach.dll"), "atdetach_call");
    if (!call) return 2;
    call(let_go);
    static Sleeper sleeper;
    static Passes passes;
    if (in_a_pass) engine->RegisterForCallbacks(&sleeper);
    else engine->RegisterForCallbacks(&passes);
    engine->StartEngine();
    if (in_a_pass ? WaitForSingleObject(sleeper.inside, 3000) != WAIT_OBJECT_0 : !passes.wait()) return 3;
    ExitProcess(7);
}

static void child(const char *title, const char *argument)
{
    char me[MAX_PATH], line[MAX_PATH + 16];
    GetModuleFileNameA(NULL, me, sizeof me);
    sprintf(line, "\"%s\" %s", me, argument);
    STARTUPINFOA how;
    memset(&how, 0, sizeof how);
    how.cb = sizeof how;
    PROCESS_INFORMATION p;
    if (!CreateProcessA(me, line, NULL, NULL, FALSE, 0, NULL, NULL, &how, &p)) {
        printf("%s: cannot start\n", title);
        return;
    }
    bool ended = WaitForSingleObject(p.hProcess, 10000) == WAIT_OBJECT_0;
    if (!ended) TerminateProcess(p.hProcess, 1);
    DWORD code = 0;
    GetExitCodeProcess(p.hProcess, &code);
    if (ended && code == 0) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no mastering voice\n");
        exit(0);
    }
    if (ended) printf("%s: ended with %lu\n", title, code);
    else printf("%s: does not end\n", title);
    CloseHandle(p.hThread);
    CloseHandle(p.hProcess);
}

int main(int argc, char **argv)
{
    if (argc > 1) return end(argv[1][0] == 'p');
    child("in a pass", "pass");
    child("as it runs", "runs");
    return 0;
}
