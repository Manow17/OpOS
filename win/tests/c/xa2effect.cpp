/* XAudio2 2.9: what voices ask of their effects. Every call an effect gets,
   with its arguments and the references held, when a voice is made, given
   another chain, played, stopped, switched and destroyed; which chains are
   refused, and what an effect's own failure comes out as. */
// toolchains: mt md mingw-msvcrt mingw-ucrt
// libs: ole32
#include "helpers/xa2.h"

static IXAudio2 *engine;

/* A chain of up to three effects. */
struct Chain {
    XAUDIO2_EFFECT_DESCRIPTOR list[3];
    XAUDIO2_EFFECT_CHAIN chain;
    Chain()
    {
        chain.EffectCount = 0;
        chain.pEffectDescriptors = list;
    }
    Chain &add(Effect *effect, UINT32 channels, BOOL on = TRUE)
    {
        XAUDIO2_EFFECT_DESCRIPTOR d = {effect->unknown(), on, channels};
        list[chain.EffectCount++] = d;
        return *this;
    }
    operator const XAUDIO2_EFFECT_CHAIN *() const { return &chain; }
};

static HRESULT source(IXAudio2SourceVoice **voice, UINT32 channels, UINT32 rate, const XAUDIO2_EFFECT_CHAIN *chain, UINT32 flags = 0)
{
    WAVEFORMATEX f = pcm(channels, rate, 16);
    return engine->CreateSourceVoice(voice, &f, flags, 2, NULL, NULL, chain);
}

static void done(const char *what, HRESULT result)
{
    tell();
    printf("  = %s: %s\n", what, code(result));
}

/* ---- Making voices, changing chains --------------------------------------------- */

static void sequences(void)
{
    puts("the calls at a voice's creation and end:");
    Effect *a = new Effect("a"), *b = new Effect("b"), *plain = new Effect("plain");
    a->log_refs = b->log_refs = plain->log_refs = true;
    plain->parameters = false;
    IXAudio2SourceVoice *voice = NULL;
    IXAudio2SubmixVoice *submix = NULL;

    HRESULT r = source(&voice, 2, 44100, Chain().add(a, 2));
    done("source voice, 44100 Hz", r);
    r = voice->SetEffectChain(Chain().add(b, 2));
    done("SetEffectChain, another", r);
    r = voice->SetEffectChain(Chain().add(b, 2));
    done("SetEffectChain, the same", r);
    r = voice->SetEffectChain(NULL);
    done("SetEffectChain, none", r);
    voice->SetEffectChain(Chain().add(a, 2).add(b, 2));
    tell();
    voice->DestroyVoice();
    done("DestroyVoice of one with two", S_OK);

    r = source(&voice, 1, 48000, Chain().add(plain, 1));
    done("without IXAPOParameters", r);
    voice->DestroyVoice();
    tell();

    a->log_refs = b->log_refs = false;
    r = source(&voice, 2, 48000, Chain().add(a, 6).add(b, 1));
    done("2 -> 6 -> 1 channels", r);
    voice->DestroyVoice();
    forget();
    r = source(&voice, 2, 8000, Chain().add(a, 2), XAUDIO2_VOICE_NOPITCH);
    done("NOPITCH, 8000 Hz", r);
    voice->DestroyVoice();
    forget();
    r = engine->CreateSubmixVoice(&submix, 6, 44100, 0, 0, NULL, Chain().add(a, 6).add(b, 2));
    done("submix voice, 6 channels, 44100 Hz", r);
    submix->DestroyVoice();
    done("its end", S_OK);

    a->flags = 0;
    r = source(&voice, 2, 48000, Chain().add(a, 2).add(b, 2));
    done("the first not in place", r);
    voice->DestroyVoice();
    forget();
    printf("  references left: %ld %ld %ld\n", a->refs, b->refs, plain->refs);
    a->quiet = b->quiet = plain->quiet = true;
    plain->log_refs = false;
    a->Release(), b->Release(), plain->Release();
}

static void master_with_an_effect(const Library &nine)
{
    puts("a mastering voice, and an engine released with its voices:");
    IXAudio2 *other = NULL;
    nine.create(&other, 0, XAUDIO2_DEFAULT_PROCESSOR);
    other->StopEngine();
    Effect *e = new Effect("master's"), *s = new Effect("source's");
    e->zero = e->log_refs = s->log_refs = true;
    IXAudio2MasteringVoice *master = NULL;
    HRESULT r = other->CreateMasteringVoice(&master, 2, 48000, 0, NULL, Chain().add(e, 2));
    done("mastering voice", r);
    s->quiet = true, s->log_refs = false;
    WAVEFORMATEX f = pcm(2, 48000, 16);
    IXAudio2SourceVoice *voice = NULL;
    other->CreateSourceVoice(&voice, &f, 0, 2, NULL, NULL, Chain().add(s, 2));
    master->DestroyVoice();
    done("DestroyVoice, a source still sends to it", S_OK);
    voice->DestroyVoice();
    master->DestroyVoice();
    done("DestroyVoice after the source's", S_OK);
    printf("  references left: %ld %ld\n", e->refs, s->refs);

    IXAudio2MasteringVoice *silent = silent_master(other, 2, 48000);
    s->quiet = false, s->log_refs = true;
    other->CreateSourceVoice(&voice, &f, 0, 2, NULL, NULL, Chain().add(s, 2));
    forget();
    /* An effect whose voice was in a pass is reset, too. */
    if (!voice || !silent) return;
    Script(other).run(1);
    forget();
    ULONG left = other->Release();
    done("Release of the engine", S_OK);
    printf("  engine's references %lu, effect's %ld\n", left, s->refs);
    e->quiet = s->quiet = true;
    e->log_refs = s->log_refs = false;
    e->Release(), s->Release();
}

/* ---- Other channels after the effects --------------------------------------------- */

/* The levels a voice begins with, its effects leaving it `out` channels. */
static void levels(IXAudio2Voice *to, const WAVEFORMATEX *f, UINT32 out, UINT32 into)
{
    Effect *e = new Effect("mix");
    e->quiet = true;
    IXAudio2SourceVoice *voice = NULL;
    XAUDIO2_SEND_DESCRIPTOR send = {0, to};
    XAUDIO2_VOICE_SENDS sends = {1, &send};
    HRESULT r = engine->CreateSourceVoice(&voice, f, 0, 2, NULL, &sends, Chain().add(e, out));
    printf("  %d -> %u into %u: %s", f->nChannels, out, into, code(r));
    if (SUCCEEDED(r)) {
        float got[64] = {0};
        voice->GetOutputMatrix(to, out, into, got);
        print_floats(got, (int)(out * into));
        voice->DestroyVoice();
    }
    printf(" (references left: %ld)\n", e->refs);
    e->Release();
}

static void downmixes(IXAudio2Voice *master)
{
    puts("levels after effects that change the channels:");
    WAVEFORMATEXTENSIBLE surround = extensible(6, 48000, 16, 16, 0x60f), side = extensible(2, 48000, 16, 16, 0x600);
    WAVEFORMATEX stereo = pcm(2, 48000, 16);
    IXAudio2SubmixVoice *wide = NULL;
    engine->CreateSubmixVoice(&wide, 6, 48000);
    for (UINT32 out = 1; out <= 8; out++) {
        levels(master, &surround.Format, out, 2);
        levels(master, &stereo, out, 2);
        levels(wide, &side.Format, out, 6);
    }
    wide->DestroyVoice();
}

/* ---- What is refused ------------------------------------------------------------- */

static void refusal(const char *name, const XAUDIO2_EFFECT_CHAIN *chain, Effect *effect = NULL, UINT32 channels = 2)
{
    IXAudio2SourceVoice *made = untouched<IXAudio2SourceVoice>(), *there = NULL;
    HRESULT r = source(&made, channels, 48000, chain);
    printf("  %-34s %s", name, code(r));
    if (SUCCEEDED(r)) made->DestroyVoice();
    else printf(", %s", out_is(made));
    source(&there, channels, 48000, NULL);
    HRESULT set = there->SetEffectChain(chain);
    printf("; SetEffectChain %s", code(set));
    there->DestroyVoice();
    if (effect) printf("; %ld left", effect->refs);
    puts("");
}

static void refusals(void)
{
    puts("chains taken and refused:");
    Effect *e = new Effect("e");
    e->quiet = true;
    XAUDIO2_EFFECT_CHAIN none = {0, NULL}, no_list = {1, NULL};
    Chain empty, no_effect;
    refusal("count 0, no list", &none);
    refusal("count 0", empty);
    refusal("count 1, no list", &no_list);
    no_effect.add(e, 2);
    no_effect.list[0].pEffect = NULL;
    refusal("no effect", no_effect);
    refusal("0 channels", Chain().add(e, 0), e);
    refusal("65 channels", Chain().add(e, 65), e);
    refusal("InitialState 2", Chain().add(e, 2, 2), e);
    refusal("the same twice", Chain().add(e, 2).add(e, 2), e);

    static const HRESULT codes[] = {E_FAIL, E_OUTOFMEMORY, E_INVALIDARG, S_FALSE};
    for (size_t i = 0; i < sizeof codes / sizeof *codes; i++) {
        char name[60];
        if (FAILED(codes[i])) {
            e->properties_result = codes[i];
            sprintf(name, "properties: %s", code(codes[i]));
            refusal(name, Chain().add(e, 2), e);
            e->properties_result = S_OK;
        }
        e->lock_result = codes[i];
        sprintf(name, "LockForProcess: %s", code(codes[i]));
        refusal(name, Chain().add(e, 2), e);
        e->lock_result = S_OK;
        e->input_result = e->output_result = codes[i];
        sprintf(name, "formats: %s", code(codes[i]));
        refusal(name, Chain().add(e, 2), e);
        e->input_result = e->output_result = S_OK;
    }
    static const UINT32 flags[] = {0, 0x10, 0x20, 0x30, 0x40, 0xffffffdf};
    for (size_t i = 0; i < sizeof flags / sizeof *flags; i++) {
        char name[60];
        e->flags = flags[i];
        sprintf(name, "effect flags %x", flags[i]);
        refusal(name, Chain().add(e, 2), e);
    }
    IXAudio2SourceVoice *voice = untouched<IXAudio2SourceVoice>();
    e->flags = 0x1f;
    HRESULT r = source(&voice, 2, 48000, Chain().add(e, 6));
    printf("  channels must match, 2 -> 6: %s\n", code(r));
    voice->DestroyVoice();
    e->flags = 0x3e;
    voice = untouched<IXAudio2SourceVoice>();
    r = source(&voice, 2, 48000, Chain().add(e, 6));
    printf("  in place required, 2 -> 6: %s, %s\n", code(r), out_is(voice));

    Effect *first = new Effect("first"), *second = new Effect("second");
    second->properties_result = E_FAIL;
    r = source(&voice, 2, 48000, Chain().add(first, 2).add(second, 2));
    done("the second has no properties", r);
    second->properties_result = S_OK;
    second->lock_result = E_FAIL;
    r = source(&voice, 2, 48000, Chain().add(first, 2).add(second, 2));
    done("the second cannot be locked", r);
    printf("  references left: %ld %ld\n", first->refs, second->refs);
    first->Release(), second->Release();

    /* The channels a voice puts out cannot change. (Windows forgets the
       effect it refuses here, with its references.) */
    e->flags = 0x1e;
    source(&voice, 2, 48000, NULL);
    r = voice->SetEffectChain(Chain().add(e, 6));
    printf("  SetEffectChain, 2 -> 6: %s\n", code(r));
    voice->DestroyVoice();
}

/* ---- Processing --------------------------------------------------------------------- */

static void processing(void)
{
    puts("Process, pass by pass:");
    Script script(engine);
    Effect *e = new Effect("e"), *wide = new Effect("wide"), *apart = new Effect("apart");
    IXAudio2SourceVoice *voice = NULL;
    source(&voice, 2, 44100, Chain().add(e, 2));
    forget();
    e->log_process = true;
    script.log = false;
    script.run(9, [&](int pass) {
        say(" pass %d", pass);
        if (pass == 1) say(", Start"), voice->Start();
        if (pass == 2) {
            XAUDIO2_BUFFER b = zeros(1, 442 * 4 * 3, XAUDIO2_END_OF_STREAM);
            say(", a buffer"), voice->SubmitSourceBuffer(&b);
        }
        if (pass == 3) say(", disabled"), voice->DisableEffect(0);
        if (pass == 4) say(", enabled"), voice->EnableEffect(0);
        if (pass == 7) say(", Stop"), voice->Stop();
        say("\n");
    });
    tell();
    voice->DestroyVoice();
    forget();

    puts("two effects, one that changes the channels and one not in place:");
    apart->flags = 0x0e;
    source(&voice, 2, 48000, Chain().add(wide, 6, FALSE).add(apart, 6));
    forget();
    wide->log_process = apart->log_process = true;
    XAUDIO2_BUFFER b = zeros(1, 960 * 4, XAUDIO2_END_OF_STREAM);
    voice->SubmitSourceBuffer(&b);
    voice->Start();
    script.run(3);
    tell();
    voice->DestroyVoice();
    forget();

    puts("a submix of 44100 Hz, nothing sent to it:");
    IXAudio2SubmixVoice *submix = NULL;
    engine->CreateSubmixVoice(&submix, 2, 44100, 0, 0, NULL, Chain().add(e, 2));
    forget();
    script.run(2);
    tell();
    submix->DestroyVoice();
    e->quiet = wide->quiet = apart->quiet = true;
    e->Release(), wide->Release(), apart->Release();
    forget();
}

/* ---- Switches and parameters ------------------------------------------------------------ */

static void switches(void)
{
    puts("switches and parameters (the engine stands):");
    Effect *e = new Effect("e"), *plain = new Effect("plain");
    plain->parameters = false;
    IXAudio2SourceVoice *voice = NULL, *bare = NULL;
    source(&voice, 2, 48000, Chain().add(e, 2, FALSE).add(plain, 2));
    source(&bare, 2, 48000, NULL);
    forget();
    for (UINT32 i = 0; i < 2; i++) {
        BOOL on = 7;
        voice->GetEffectState(i, &on);
        printf("  effect %u at first: %d\n", i, on);
    }
    SHOW("EnableEffect 0", voice->EnableEffect(0));
    SHOW("EnableEffect 2 of 2", voice->EnableEffect(2));
    SHOW("DisableEffect 2 of 2", voice->DisableEffect(2));
    SHOW("EnableEffect in no set", voice->EnableEffect(0, XAUDIO2_INVALID_OPSET));
    SHOW("EnableEffect without effects", bare->EnableEffect(0));
    BYTE five[5] = {5, 1, 2, 3, 4}, got[80];
    memset(got, 0, sizeof got);
    HRESULT set = voice->SetEffectParameters(0, five, sizeof five), get = voice->GetEffectParameters(0, got, sizeof five);
    printf("  SetEffectParameters %s, GetEffectParameters %s, first byte %u\n", code(set), code(get), got[0]);
    SHOW("SetEffectParameters, no data", voice->SetEffectParameters(0, NULL, 5));
    SHOW("SetEffectParameters, 0 bytes", voice->SetEffectParameters(0, five, 0));
    SHOW("SetEffectParameters 2 of 2", voice->SetEffectParameters(2, five, 5));
    SHOW("SetEffectParameters in no set", voice->SetEffectParameters(0, five, 5, XAUDIO2_INVALID_OPSET));
    SHOW("SetEffectParameters, no IXAPOParameters", voice->SetEffectParameters(1, five, 5));
    SHOW("GetEffectParameters, no data", voice->GetEffectParameters(0, NULL, 5));
    SHOW("GetEffectParameters, 0 bytes", voice->GetEffectParameters(0, got, 0));
    SHOW("GetEffectParameters 2 of 2", voice->GetEffectParameters(2, got, 5));
    SHOW("GetEffectParameters, no IXAPOParameters", voice->GetEffectParameters(1, got, 5));
    puts("  and the effects heard:");
    tell();

    puts("the same with the engine running:");
    voice->Start();
    Script script(engine);
    script.log = false;
    script.run(4, [&](int pass) {
        say(" pass %d\n", pass);
        if (pass == 1) {
            five[0] = 9;
            voice->SetEffectParameters(0, five, 5);
            voice->DisableEffect(1);
            five[0] = 1;
        }
        if (pass == 2) {
            BOOL on = 7;
            voice->GetEffectState(1, &on);
            say("  effect 1 is %d\n", on);
        }
    });
    tell();
    voice->DestroyVoice(), bare->DestroyVoice();
    e->quiet = plain->quiet = true;
    e->Release(), plain->Release();
    forget();
}

/* ---- Calls while an effect works --------------------------------------------------- */

/* Its second Process waits for the main thread, then calls the engine itself. */
struct Waiting : Effect {
    IXAudio2SourceVoice *voice;
    HANDLE inside, go;
    bool answered;
    Waiting() : Effect("waiting"), voice(NULL), inside(CreateEventA(NULL, FALSE, FALSE, NULL)), go(CreateEventA(NULL, FALSE, FALSE, NULL)), answered(false) { quiet = true; }
    CALL(void, Process)(UINT32 ins, const XAPO_PROCESS_BUFFER_PARAMETERS *in, UINT32 outs, XAPO_PROCESS_BUFFER_PARAMETERS *out, BOOL enabled)
    {
        Effect::Process(ins, in, outs, out, enabled);
        if (passes != 2) return;
        SetEvent(inside);
        answered = WaitForSingleObject(go, 3000) == WAIT_OBJECT_0;
        XAUDIO2_BUFFER b = zeros(3, 480 * 4);
        IXAudio2SourceVoice *other = NULL;
        float volume = 0;
        BYTE bytes[4] = {4};
        say("  from Process: SubmitSourceBuffer %s", code(voice->SubmitSourceBuffer(&b)));
        say(", SetVolume %s", code(voice->SetVolume(0.25f)));
        voice->GetVolume(&volume);
        say(" %g", volume);
        say(", SetEffectParameters %s", code(voice->SetEffectParameters(0, bytes, 4)));
        say(", Stop %s", code(voice->Stop()));
        say(", Start %s", code(voice->Start()));
        say(", FlushSourceBuffers %s", code(voice->FlushSourceBuffers()));
        say(",\n    SetOutputVoices %s", code(voice->SetOutputVoices(NULL)));
        say(", SetEffectChain %s", code(voice->SetEffectChain(NULL)));
        say(", CreateSourceVoice %s", code(source(&other, 2, 48000, NULL)));
        say(", CommitChanges %s\n", code(engine->CommitChanges(0)));
        voice->DestroyVoice();
    }
};

static void meanwhile(void)
{
    puts("calls while an effect's Process waits:");
    Waiting *e = new Waiting;
    source(&e->voice, 2, 48000, Chain().add(e, 2));
    XAUDIO2_BUFFER b = zeros(1, 480 * 4 * 4);
    e->voice->SubmitSourceBuffer(&b);
    e->voice->Start();
    forget();
    engine->StartEngine();
    printf("  it waits: %d\n", WaitForSingleObject(e->inside, 3000) == WAIT_OBJECT_0);
    float volume = 0;
    BYTE bytes[4] = {7};
    IXAudio2SourceVoice *other = NULL;
    b = zeros(2, 480 * 4);
    printf("  from outside: SetVolume %s", code(e->voice->SetVolume(0.5f)));
    e->voice->GetVolume(&volume);
    printf(" %g", volume);
    XAUDIO2_VOICE_STATE state;
    e->voice->GetState(&state);
    printf(", GetState %u queued", state.BuffersQueued);
    printf(", SubmitSourceBuffer %s", code(e->voice->SubmitSourceBuffer(&b)));
    printf(", SetEffectParameters %s", code(e->voice->SetEffectParameters(0, bytes, 4)));
    printf(", DisableEffect %s", code(e->voice->DisableEffect(0)));
    printf(", StartEngine %s", code(engine->StartEngine()));
    printf(", CreateSourceVoice %s\n", code(source(&other, 2, 48000, NULL)));
    SetEvent(e->go);
    engine->StopEngine();
    tell();
    printf("  none of them waited: %d\n", e->answered);
    if (other) other->DestroyVoice();
    e->voice->DestroyVoice();
    printf("  references left: %ld\n", e->refs);
    e->Release();
}

/* Its SetParameters waits for the main thread, then calls the engine itself. */
struct Taking : Effect {
    IXAudio2SourceVoice *voice;
    HANDLE inside, go;
    bool answered;
    Taking() : Effect("taking"), voice(NULL), inside(CreateEventA(NULL, FALSE, FALSE, NULL)), go(CreateEventA(NULL, FALSE, FALSE, NULL)), answered(false) { quiet = true; }
    CALL(void, SetParameters)(const void *bytes, UINT32 size)
    {
        Effect::SetParameters(bytes, size);
        if (held[0] != 7) return;
        SetEvent(inside);
        answered = WaitForSingleObject(go, 3000) == WAIT_OBJECT_0;
        XAUDIO2_BUFFER b = zeros(3, 480 * 4);
        IXAudio2SourceVoice *other = NULL;
        say("  from SetParameters on the %s thread: SubmitSourceBuffer %s", who(), code(voice->SubmitSourceBuffer(&b)));
        say(", SetVolume %s", code(voice->SetVolume(0.25f)));
        say(", SetEffectChain %s", code(voice->SetEffectChain(NULL)));
        say(", CreateSourceVoice %s\n", code(source(&other, 2, 48000, NULL)));
    }
};

static void taking_parameters(void)
{
    puts("calls while an effect's SetParameters waits in a pass:");
    Taking *e = new Taking;
    source(&e->voice, 2, 48000, Chain().add(e, 2));
    forget();
    Passes passes;
    engine->RegisterForCallbacks(&passes);
    engine->StartEngine();
    printf("  passes: %d\n", passes.wait());
    BYTE bytes[4] = {7};
    printf("  SetEffectParameters %s\n", code(e->voice->SetEffectParameters(0, bytes, 4)));
    printf("  it waits: %d\n", WaitForSingleObject(e->inside, 3000) == WAIT_OBJECT_0);
    XAUDIO2_BUFFER b = zeros(1, 480 * 4);
    XAUDIO2_VOICE_STATE state;
    IXAudio2SourceVoice *other = NULL;
    printf("  from outside: SubmitSourceBuffer %s", code(e->voice->SubmitSourceBuffer(&b)));
    printf(", SetVolume %s", code(e->voice->SetVolume(0.5f)));
    e->voice->GetState(&state);
    printf(", GetState %u queued", state.BuffersQueued);
    printf(", CreateSourceVoice %s\n", code(source(&other, 2, 48000, NULL)));
    SetEvent(e->go);
    engine->StopEngine();
    engine->UnregisterForCallbacks(&passes);
    tell();
    printf("  none of them waited: %d\n", e->answered);
    if (other) other->DestroyVoice();
    e->voice->DestroyVoice();
    printf("  references left: %ld\n", e->refs);
    e->Release();
}

int main(void)
{
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    Library nine = library("xaudio2_9.dll");
    HRESULT r = nine.create(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR);
    if (FAILED(r)) return printf("no engine: %s\n", code(r)), 1;
    engine->StopEngine();
    IXAudio2MasteringVoice *master = silent_master(engine, 2, 48000);
    if (!master) return 0;
    sequences();
    master_with_an_effect(nine);
    downmixes(master);
    refusals();
    processing();
    switches();
    meanwhile();
    taking_parameters();
    master->DestroyVoice();
    ULONG left = engine->Release();
    printf("released: %lu\n", left);
    CoUninitialize();
    return 0;
}
