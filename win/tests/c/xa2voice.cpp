/* XAudio2 2.9: what voices are told and what they say. Which send lists,
   volumes, matrices, filters, ratios and rates the setters take, what the
   getters answer before and after, operation sets, the matrices voices
   begin with, and what new sends or effects leave as it was. */
// toolchains: mt md mingw-msvcrt mingw-ucrt
// libs: ole32
#include "helpers/xa2.h"

static IXAudio2 *engine;
static IXAudio2MasteringVoice *master;
static Passes passes;

static IXAudio2SourceVoice *source(UINT32 flags = 0, const XAUDIO2_VOICE_SENDS *sends = NULL, UINT32 rate = 48000, float ratio = 2, const XAUDIO2_EFFECT_CHAIN *chain = NULL)
{
    WAVEFORMATEX f = pcm(2, rate, 16);
    IXAudio2SourceVoice *voice = NULL;
    HRESULT r = engine->CreateSourceVoice(&voice, &f, flags, ratio, NULL, sends, chain);
    if (FAILED(r)) printf("  (no source: %s)\n", code(r));
    return voice;
}

static IXAudio2SubmixVoice *submix(UINT32 channels, UINT32 rate = 48000, UINT32 flags = 0, UINT32 stage = 0)
{
    IXAudio2SubmixVoice *voice = NULL;
    engine->CreateSubmixVoice(&voice, channels, rate, flags, stage);
    return voice;
}

/* ---- Sends ---------------------------------------------------------------- */

static void sends(void)
{
    puts("send lists (source 48000, source 44100, NOSRC source, submix of stage 1; SetOutputVoices):");
    IXAudio2SubmixVoice *first = submix(2), *later = submix(2, 48000, 0, 2), *slow = submix(2, 44100, 0, 2), *wide = submix(6, 48000, 0, 2), *same = submix(2, 48000, 0, 1);
    IXAudio2SourceVoice *a_source = source(), *told = source();
    struct { const char *name; UINT32 count; XAUDIO2_SEND_DESCRIPTOR send[2]; } lists[] = {
        {"the master", 1, {{0, master}, {0, NULL}}}, {"stage 0", 1, {{0, first}, {0, NULL}}}, {"stage 1", 1, {{0, same}, {0, NULL}}},
        {"stage 2", 1, {{0, later}, {0, NULL}}}, {"with a filter", 1, {{XAUDIO2_SEND_USEFILTER, later}, {0, NULL}}}, {"flag 1", 1, {{1, later}, {0, NULL}}},
        {"flag 8", 1, {{8, later}, {0, NULL}}}, {"flags 81", 1, {{0x81, later}, {0, NULL}}}, {"nobody", 1, {{0, NULL}, {0, NULL}}}, {"one and nobody", 2, {{0, later}, {0, NULL}}},
        {"one twice", 2, {{0, later}, {0, later}}}, {"twice, one filtered", 2, {{0, later}, {XAUDIO2_SEND_USEFILTER, later}}}, {"44100 Hz", 1, {{0, slow}, {0, NULL}}},
        {"48000 and 44100 Hz", 2, {{0, later}, {0, slow}}}, {"2 and 6 channels", 2, {{0, later}, {0, wide}}}, {"a source voice", 1, {{0, a_source}, {0, NULL}}},
        {"a list, count 0", 0, {{0, later}, {0, NULL}}},
    };
    WAVEFORMATEX f48 = pcm(2, 48000, 16), f44 = pcm(2, 44100, 16);
    for (size_t i = 0; i < sizeof lists / sizeof *lists; i++) {
        XAUDIO2_VOICE_SENDS list = {lists[i].count, lists[i].send};
        printf("  %-20s", lists[i].name);
        for (int kind = 0; kind < 4; kind++) {
            IXAudio2Voice *voice = NULL;
            HRESULT r = kind == 3 ? engine->CreateSubmixVoice((IXAudio2SubmixVoice **)&voice, 2, 48000, 0, 1, &list)
                                  : engine->CreateSourceVoice((IXAudio2SourceVoice **)&voice, kind == 1 ? &f44 : &f48, kind == 2 ? XAUDIO2_VOICE_NOSRC : 0, 2, NULL, &list);
            printf(" %s", r == XAUDIO2_E_INVALID_CALL ? "invalid" : code(r));
            if (SUCCEEDED(r)) voice->DestroyVoice();
        }
        HRESULT set = told->SetOutputVoices(&list);
        printf("; %s\n", code(set));
    }
    XAUDIO2_VOICE_SENDS list = {0, NULL};
    SHOW("SetOutputVoices, none", told->SetOutputVoices(&list));
    list.SendCount = 1;
    SHOW("count 1, no list", told->SetOutputVoices(&list));
    SHOW("NULL", told->SetOutputVoices(NULL));
    XAUDIO2_SEND_DESCRIPTOR self = {0, same};
    list.pSends = &self;
    SHOW("a submix to itself", same->SetOutputVoices(&list));
    SHOW("the master, NULL", master->SetOutputVoices(NULL));

    XAUDIO2_SEND_DESCRIPTOR many[70];
    IXAudio2SubmixVoice *each[70];
    for (int i = 0; i < 70; i++) {
        each[i] = submix(1, 48000, 0, 3);
        many[i].Flags = 0;
        many[i].pOutputVoice = each[i];
    }
    list.SendCount = 70, list.pSends = many;
    SHOW("70 sends", told->SetOutputVoices(&list));
    told->SetOutputVoices(NULL);
    for (int i = 0; i < 70; i++) each[i]->DestroyVoice();
    told->DestroyVoice(), a_source->DestroyVoice();
    first->DestroyVoice(), later->DestroyVoice(), slow->DestroyVoice(), wide->DestroyVoice(), same->DestroyVoice();
}

/* ---- Volumes ---------------------------------------------------------------- */

static float volume(IXAudio2Voice *voice)
{
    float v = -7;
    voice->GetVolume(&v);
    return v;
}

static void volumes(void)
{
    puts("volumes:");
    IXAudio2SourceVoice *voice = source();
    static const unsigned levels[] = {0, 0x3f000000, 0xbf800000, 0x4b800000, 0x4b800001, 0xcb800000, 0xcb800001, 0x7f800000, 0x7fc00000};
    for (size_t i = 0; i < sizeof levels / sizeof *levels; i++) {
        voice->SetVolume(0.25f);
        HRESULT r = voice->SetVolume(from_bits(levels[i]));
        printf("  SetVolume %08x: %s, now %g\n", levels[i], code(r), volume(voice));
    }
    voice->GetVolume(NULL);
    float two[2] = {0.25f, 0.5f}, wild[2] = {1e30f, from_bits(0x7fc00000)}, got[4];
    SHOW("SetChannelVolumes 0", voice->SetChannelVolumes(0, two));
    SHOW("SetChannelVolumes 1 of 2", voice->SetChannelVolumes(1, two));
    SHOW("SetChannelVolumes 3 of 2", voice->SetChannelVolumes(3, got));
    SHOW("SetChannelVolumes 2, NULL", voice->SetChannelVolumes(2, NULL));
    SHOW("SetChannelVolumes 2", voice->SetChannelVolumes(2, two));
    for (UINT32 count = 1; count <= 3; count++) {
        got[0] = got[1] = got[2] = -7;
        voice->GetChannelVolumes(count, got);
        printf("  GetChannelVolumes %u:", count);
        print_floats(got, 3);
        puts("");
    }
    SHOW("SetChannelVolumes, not checked", voice->SetChannelVolumes(2, wild));
    voice->GetChannelVolumes(2, got);
    printf("  they are:");
    print_floats(got, 2);
    puts("");
    SHOW("the master's channels", master->SetChannelVolumes(2, two));
    got[0] = -7;
    master->GetChannelVolumes(2, got);
    printf("  and got: %g\n", got[0]);
    voice->DestroyVoice();
}

/* ---- Output matrices ----------------------------------------------------------- */

static void show_matrix(const char *what, IXAudio2Voice *voice, IXAudio2Voice *to, UINT32 from, UINT32 into, int count)
{
    float got[64];
    for (int i = 0; i < 64; i++) got[i] = -7;
    voice->GetOutputMatrix(to, from, into, got);
    printf("  %s:", what);
    print_floats(got, count);
    puts("");
}

static void matrices(void)
{
    puts("output matrices:");
    IXAudio2SubmixVoice *stereo = submix(2), *wide = submix(6), *other = submix(2);
    XAUDIO2_SEND_DESCRIPTOR both[2] = {{0, stereo}, {0, wide}};
    XAUDIO2_VOICE_SENDS two = {2, both}, none = {0, NULL};
    IXAudio2SourceVoice *one = source(), *twice = source(0, &two), *alone = source(0, &none);
    float m[64], wild[4] = {1e30f, from_bits(0x7fc00000), 3, 4};
    for (int i = 0; i < 64; i++) m[i] = (float)(i + 1);
    SHOW("no destination, one send", one->SetOutputMatrix(NULL, 2, 2, m));
    show_matrix("got without one", one, NULL, 2, 2, 5);
    show_matrix("got from the master", one, master, 2, 2, 5);
    SHOW("no destination, two sends", twice->SetOutputMatrix(NULL, 2, 2, m));
    show_matrix("got", twice, NULL, 2, 2, 4);
    SHOW("no destination, no send", alone->SetOutputMatrix(NULL, 2, 2, m));
    SHOW("a voice it does not send to", one->SetOutputMatrix(other, 2, 2, m));
    show_matrix("got", one, other, 2, 2, 4);
    SHOW("itself", one->SetOutputMatrix(one, 2, 2, m));
    SHOW("NULL levels", one->SetOutputMatrix(master, 2, 2, NULL));
    SHOW("1 x 2", one->SetOutputMatrix(master, 1, 2, m));
    SHOW("3 x 2", one->SetOutputMatrix(master, 3, 2, m));
    SHOW("the master's own", master->SetOutputMatrix(NULL, 2, 2, m));
    SHOW("not checked", one->SetOutputMatrix(NULL, 2, 2, wild));
    show_matrix("got", one, NULL, 2, 2, 4);
    /* Fewer destination channels than there are set the first rows. */
    for (UINT32 into = 0; into <= 7; into++) {
        twice->SetOutputVoices(&two);
        HRESULT r = twice->SetOutputMatrix(wide, 2, into, m);
        printf("  2 x %u into 6: %s\n", into, code(r));
        show_matrix("  then", twice, wide, 2, 6, 12);
    }
    show_matrix("got as 2 x 5", twice, wide, 2, 5, 4);
    one->GetOutputMatrix(master, 2, 2, NULL);
    one->DestroyVoice(), twice->DestroyVoice(), alone->DestroyVoice();
    stereo->DestroyVoice(), wide->DestroyVoice(), other->DestroyVoice();
}

static void default_matrices(void)
{
    puts("matrices voices begin with:");
    for (UINT32 into = 1; into <= 9; into++) {
        IXAudio2SubmixVoice *to = submix(into, 48000, 0, 1);
        XAUDIO2_SEND_DESCRIPTOR send = {0, to};
        XAUDIO2_VOICE_SENDS list = {1, &send};
        for (UINT32 from = 1; from <= 9; from++) {
            WAVEFORMATEX f = pcm(from, 48000, 16);
            IXAudio2SourceVoice *voice = NULL;
            engine->CreateSourceVoice(&voice, &f, 0, 2, NULL, &list);
            float got[81];
            voice->GetOutputMatrix(to, from, into, got);
            printf("  %u -> %u:", from, into);
            for (UINT32 i = 0; i < from * into; i++) printf("%s%.9g", i && i % from == 0 ? " / " : " ", got[i]);
            puts("");
            voice->DestroyVoice();
        }
        to->DestroyVoice();
    }
    puts("matrices of sources with a channel mask:");
    static const struct { UINT32 channels; DWORD mask; } masks[] = {
        {1, 1}, {1, 4}, {1, 8}, {1, 0x10}, {1, 0x100}, {1, 0x40000}, {2, 3}, {2, 0xc}, {2, 0x30}, {2, 0x600}, {3, 7}, {3, 0xb}, {4, 0x33}, {4, 0x603}, {4, 0xf}, {5, 0x37}, {5, 0x3b}, {6, 0x3f}, {6, 0x60f}, {8, 0xff}, {8, 0x63f},
    };
    static const UINT32 intos[] = {1, 2, 4, 6, 8};
    for (size_t d = 0; d < sizeof intos / sizeof *intos; d++) {
        IXAudio2SubmixVoice *to = submix(intos[d], 48000, 0, 1);
        XAUDIO2_SEND_DESCRIPTOR send = {0, to};
        XAUDIO2_VOICE_SENDS list = {1, &send};
        for (size_t i = 0; i < sizeof masks / sizeof *masks; i++) {
            UINT32 from = masks[i].channels;
            WAVEFORMATEXTENSIBLE e = extensible(from, 48000, 16, 16, masks[i].mask);
            IXAudio2SourceVoice *voice = NULL;
            engine->CreateSourceVoice(&voice, &e.Format, 0, 2, NULL, &list);
            float got[64];
            voice->GetOutputMatrix(to, from, intos[d], got);
            printf("  %lx -> %u:", masks[i].mask, intos[d]);
            for (UINT32 k = 0; k < from * intos[d]; k++) printf("%s%.9g", k && k % from == 0 ? " / " : " ", got[k]);
            puts("");
            voice->DestroyVoice();
        }
        to->DestroyVoice();
    }
}

/* ---- Filters --------------------------------------------------------------------- */

static void show_filter(const char *what, IXAudio2Voice *voice, bool of_send = false, IXAudio2Voice *to = NULL)
{
    XAUDIO2_FILTER_PARAMETERS p = {-7, -7, -7};
    if (of_send) voice->GetOutputFilterParameters(to, &p);
    else voice->GetFilterParameters(&p);
    printf("  %s: type %d, %g, %g\n", what, p.Type, p.Frequency, p.OneOverQ);
}

static void filters(void)
{
    puts("filters:");
    IXAudio2SubmixVoice *to = submix(2, 48000, 0, 1), *bare = submix(2, 48000, 0, 1), *with = submix(2, 48000, XAUDIO2_VOICE_USEFILTER);
    XAUDIO2_SEND_DESCRIPTOR both[2] = {{XAUDIO2_SEND_USEFILTER, to}, {0, bare}};
    XAUDIO2_VOICE_SENDS list = {2, both}, single = {1, both};
    IXAudio2SourceVoice *voice = source(XAUDIO2_VOICE_USEFILTER, &list), *plain = source(), *one = source(0, &single);
    show_filter("at first", voice);
    show_filter("a submix's", with);
    show_filter("without USEFILTER", plain);
    show_filter("the master's", master);
    XAUDIO2_FILTER_PARAMETERS p = {HighPassFilter, 0.25f, 0.75f};
    SHOW("without USEFILTER", plain->SetFilterParameters(&p));
    SHOW("the master", master->SetFilterParameters(&p));
    SHOW("NULL", voice->SetFilterParameters(NULL));
    static const struct { int type; unsigned frequency, q; } tried[] = {
        {-1, 0x3f000000, 0x3f800000}, {0, 0x3f000000, 0x3f800000}, {3, 0x3f000000, 0x3f800000}, {5, 0x3f000000, 0x3f800000}, {6, 0x3f000000, 0x3f800000},
        {0, 0, 0x3f800000}, {0, 0x3f800000, 0x3f800000}, {0, 0x3f800001, 0x3f800000}, {0, 0xbdcccccd, 0x3f800000}, {0, 0x7fc00000, 0x3f800000},
        {0, 0x3f000000, 0}, {0, 0x3f000000, 0xbf800000}, {0, 0x3f000000, 0x00800000}, {0, 0x3f000000, 0x3fc00000}, {0, 0x3f000000, 0x3fc00001}, {0, 0x3f000000, 0x7fc00000},
        {4, 0x3f000000, 0}, {5, 0x3f000000, 0x40000000},
    };
    for (size_t i = 0; i < sizeof tried / sizeof *tried; i++) {
        XAUDIO2_FILTER_PARAMETERS t = {tried[i].type, from_bits(tried[i].frequency), from_bits(tried[i].q)};
        char name[60];
        sprintf(name, "type %d, frequency %08x, 1/Q %08x", t.Type, tried[i].frequency, tried[i].q);
        SHOW(name, voice->SetFilterParameters(&t));
    }
    voice->GetFilterParameters(NULL);
    SHOW("a send with a filter", voice->SetOutputFilterParameters(to, &p));
    SHOW("a send without", voice->SetOutputFilterParameters(bare, &p));
    SHOW("no destination, two sends", voice->SetOutputFilterParameters(NULL, &p));
    SHOW("no destination, one send", one->SetOutputFilterParameters(NULL, &p));
    SHOW("no destination, one without", plain->SetOutputFilterParameters(NULL, &p));
    SHOW("not a destination", voice->SetOutputFilterParameters(master, &p));
    SHOW("a send, NULL", voice->SetOutputFilterParameters(to, NULL));
    p.Type = 6;
    SHOW("a send, type 6", voice->SetOutputFilterParameters(to, &p));
    show_filter("a send's without", voice, true, bare);
    show_filter("not a destination's", voice, true, master);
    show_filter("one send's, no destination", one, true, NULL);

    /* A submix's filter is told in the next pass, a source's in the next
       one in which it plays. */
    XAUDIO2_FILTER_PARAMETERS notch = {NotchFilter, 0.5f, 1.25f};
    with->SetFilterParameters(&notch);
    voice->SetFilterParameters(&notch);
    voice->SetOutputFilterParameters(to, &notch);
    engine->StartEngine();
    if (!passes.wait()) puts("  no passes");
    show_filter("the submix's after a pass", with);
    show_filter("a source's that is not started", voice);
    voice->Start();
    if (!passes.wait()) puts("  no passes");
    show_filter("a started one's", voice);
    show_filter("its send's", voice, true, to);
    engine->StopEngine();
    voice->DestroyVoice(), plain->DestroyVoice(), one->DestroyVoice();
    to->DestroyVoice(), bare->DestroyVoice(), with->DestroyVoice();
}

/* ---- Ratios, rates and operation sets ------------------------------------------------- */

static float ratio(IXAudio2SourceVoice *voice)
{
    float r = -7;
    voice->GetFrequencyRatio(&r);
    return r;
}

static void ratios(void)
{
    puts("frequency ratios (the engine stands):");
    IXAudio2SourceVoice *voice = source(), *four = source(0, NULL, 48000, 4), *no_pitch = source(XAUDIO2_VOICE_NOPITCH, NULL, 44100), *no_src = source(XAUDIO2_VOICE_NOSRC);
    static const unsigned values[] = {0, 0xbf800000, 0x3a7fffff, 0x3f000000, 0x40000000, 0x40200000, 0x7f800000, 0x7fc00000};
    for (size_t i = 0; i < sizeof values / sizeof *values; i++) {
        HRESULT r = voice->SetFrequencyRatio(from_bits(values[i]));
        unsigned got = bits(ratio(voice));
        if ((got & 0x7fffffff) > 0x7f800000) got = 0x7fc00000;
        printf("  %08x: %s, now %08x\n", values[i], code(r), got);
    }
    SHOW("5 with 4 at most", four->SetFrequencyRatio(5));
    printf("  now %g\n", ratio(four));
    SHOW("NOPITCH", no_pitch->SetFrequencyRatio(1));
    SHOW("NOSRC", no_src->SetFrequencyRatio(1));
    printf("  theirs: %g and %g\n", ratio(no_pitch), ratio(no_src));

    puts("source rates:");
    static const UINT32 rates[] = {0, 999, 1000, 44100, 200000, 200001};
    for (size_t i = 0; i < sizeof rates / sizeof *rates; i++) {
        HRESULT r = four->SetSourceSampleRate(rates[i]);
        XAUDIO2_VOICE_DETAILS d;
        four->GetVoiceDetails(&d);
        printf("  %u: %s, now %u, ratio %g\n", rates[i], code(r), d.InputSampleRate, ratio(four));
    }
    SHOW("NOPITCH, its own", no_pitch->SetSourceSampleRate(44100));
    SHOW("NOSRC, its own", no_src->SetSourceSampleRate(48000));
    static BYTE zeros[400];
    XAUDIO2_BUFFER buffer;
    memset(&buffer, 0, sizeof buffer);
    buffer.AudioBytes = sizeof zeros;
    buffer.pAudioData = zeros;
    four->SubmitSourceBuffer(&buffer);
    SHOW("with a buffer queued", four->SetSourceSampleRate(48000));
    four->FlushSourceBuffers();
    SHOW("after a flush", four->SetSourceSampleRate(48000));
    voice->DestroyVoice(), four->DestroyVoice(), no_pitch->DestroyVoice(), no_src->DestroyVoice();
}

static void operations(void)
{
    puts("operation sets (the engine stands):");
    IXAudio2SourceVoice *voice = source();
    SHOW("SetVolume in no set", voice->SetVolume(1, XAUDIO2_INVALID_OPSET));
    SHOW("SetFrequencyRatio in no set", voice->SetFrequencyRatio(1, XAUDIO2_INVALID_OPSET));
    SHOW("CommitChanges of no set", engine->CommitChanges(XAUDIO2_INVALID_OPSET));
    SHOW("CommitChanges of an unused set", engine->CommitChanges(12345));
    voice->SetVolume(1);
    voice->SetVolume(0.25f, 7);
    float waiting = volume(voice);
    voice->SetVolume(0.5f);
    float direct = volume(voice);
    engine->CommitChanges(7);
    printf("  volume: %g waiting in a set, %g set after it, %g committed\n", waiting, direct, volume(voice));
    voice->SetFrequencyRatio(1.5f, 7);
    float before = ratio(voice);
    HRESULT wrong = engine->CommitChanges(8);
    float still = ratio(voice);
    engine->CommitChanges(7);
    printf("  ratio: %g waiting, %g after another set's commit (%s), %g committed\n", before, still, code(wrong), ratio(voice));
    voice->SetFrequencyRatio(1.25f, 8);
    voice->SetFrequencyRatio(1.75f, 7);
    engine->CommitChanges(0);
    printf("  ratio: all sets committed, the last call's: %g\n", ratio(voice));
    voice->SetFrequencyRatio(1.125f, 7);
    voice->SetFrequencyRatio(1.25f);
    engine->CommitChanges(7);
    printf("  ratio: a set committed after a direct change: %g\n", ratio(voice));
    engine->StartEngine();
    voice->SetFrequencyRatio(1, 9);
    if (!passes.wait()) puts("  no passes");
    before = ratio(voice);
    engine->CommitChanges(9);
    if (!passes.wait()) puts("  no passes");
    printf("  ratio, the engine running: %g waiting, %g after the commit and a pass\n", before, ratio(voice));
    engine->StopEngine();
    voice->SetVolume(0.5f, 7);
    voice->DestroyVoice();
    SHOW("CommitChanges for a voice that is gone", engine->CommitChanges(7));
}

/* ---- What stays ------------------------------------------------------------------------ */

static void what_stays(void)
{
    puts("after new sends and effects:");
    IXAudio2SubmixVoice *a = submix(2), *b = submix(2);
    XAUDIO2_SEND_DESCRIPTOR ab[2] = {{0, a}, {0, b}};
    XAUDIO2_VOICE_SENDS both = {2, ab}, only = {1, ab}, bad = {3, ab};
    XAUDIO2_SEND_DESCRIPTOR twice[2] = {{0, a}, {0, a}};
    bad.SendCount = 2, bad.pSends = twice;
    IXAudio2SourceVoice *voice = source(0, &both);
    float m[4] = {0.125f, 0.25f, 0.375f, 0.5f}, loud[2] = {0.75f, 0.5f}, got[6];
    voice->SetVolume(0.5f);
    voice->SetChannelVolumes(2, loud);
    voice->SetOutputMatrix(a, 2, 2, m);
    show_matrix("set", voice, a, 2, 2, 4);
    SHOW("a refused list", voice->SetOutputVoices(&bad));
    show_matrix("  then", voice, a, 2, 2, 4);
    SHOW("the same list", voice->SetOutputVoices(&both));
    show_matrix("  then", voice, a, 2, 2, 4);
    voice->SetOutputMatrix(a, 2, 2, m);
    SHOW("one of the two", voice->SetOutputVoices(&only));
    show_matrix("  then", voice, a, 2, 2, 4);
    show_matrix("  the other", voice, b, 2, 2, 4);
    voice->GetChannelVolumes(2, got);
    printf("  volume %g, channels %g %g\n", volume(voice), got[0], got[1]);

    voice->SetOutputMatrix(a, 2, 2, m);
    Effect *same = new Effect("same"), *wide = new Effect("wide");
    same->quiet = wide->quiet = true;
    XAUDIO2_EFFECT_DESCRIPTOR two = {same->unknown(), TRUE, 2}, six = {wide->unknown(), TRUE, 6};
    XAUDIO2_EFFECT_CHAIN to_two = {1, &two}, to_six = {1, &six};
    SHOW("an effect, 2 -> 2", voice->SetEffectChain(&to_two));
    show_matrix("  then", voice, a, 2, 2, 4);
    SHOW("no effect", voice->SetEffectChain(NULL));
    voice->GetChannelVolumes(2, got);
    printf("  channels %g %g\n", got[0], got[1]);
    voice->DestroyVoice();

    voice = source(0, &only, 48000, 2, &to_six);
    XAUDIO2_VOICE_DETAILS d;
    voice->GetVoiceDetails(&d);
    printf("  made with an effect 2 -> 6: %u channels\n", d.InputChannels);
    SHOW("SetChannelVolumes 2", voice->SetChannelVolumes(2, loud));
    float six_ones[6] = {1, 1, 1, 1, 1, 1};
    SHOW("SetChannelVolumes 6", voice->SetChannelVolumes(6, six_ones));
    show_matrix("6 x 2", voice, a, 6, 2, 12);
    show_matrix("2 x 2", voice, a, 2, 2, 4);
    voice->DestroyVoice();
    same->Release();
    a->DestroyVoice(), b->DestroyVoice();
}

int main(void)
{
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    Library nine = library("xaudio2_9.dll");
    HRESULT r = nine.create(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR);
    if (FAILED(r)) return printf("no engine: %s\n", code(r)), 1;
    engine->StopEngine();
    engine->RegisterForCallbacks(&passes);
    master = silent_master(engine, 2, 48000);
    if (!master) return 0;
    sends();
    volumes();
    matrices();
    default_matrices();
    filters();
    ratios();
    operations();
    what_stays();
    master->DestroyVoice();
    ULONG left = engine->Release();
    printf("released: %lu\n", left);
    CoUninitialize();
    return 0;
}
