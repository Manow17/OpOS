/* An IMarshal of the test's own: five letters and the object itself, found
   again through a class registered in this process. */
NAMED(CLSID_LETTERS, 0x6F70A002, 0x70F0, 0x4C1D, 0x9A, 0x11, 0x4F, 0x70, 0x4F, 0x53, 0x00, 0x08);

static struct object *custom_object;
/* What GetUnmarshalClass and MarshalInterface answer. */
static HRESULT class_answer = S_OK, marshal_answer = S_OK;

static HRESULT STDMETHODCALLTYPE letters_query(IMarshal *this_, REFIID iid, void **out)
{
    (void)this_;
    return IUnknown_QueryInterface(&custom_object->face, iid, out);
}

static ULONG STDMETHODCALLTYPE letters_add_ref(IMarshal *this_)
{
    (void)this_;
    return IUnknown_AddRef(&custom_object->face);
}

static ULONG STDMETHODCALLTYPE letters_release(IMarshal *this_)
{
    (void)this_;
    return IUnknown_Release(&custom_object->face);
}

static HRESULT STDMETHODCALLTYPE letters_class(IMarshal *this_, REFIID iid, void *object, DWORD context, void *data, DWORD flags, CLSID *class_)
{
    (void)this_;
    printf("    GetUnmarshalClass %s, %s, %lu, %s, %lu\n", name_of(iid), object == custom_object ? "the object" : place(object), (unsigned long)context, place(data), (unsigned long)flags);
    *class_ = CLSID_LETTERS;
    return class_answer;
}

static HRESULT STDMETHODCALLTYPE letters_size(IMarshal *this_, REFIID iid, void *object, DWORD context, void *data, DWORD flags, DWORD *size)
{
    (void)this_;
    printf("    GetMarshalSizeMax %s, %s, %lu, %s, %lu\n", name_of(iid), object == custom_object ? "the object" : place(object), (unsigned long)context, place(data), (unsigned long)flags);
    *size = 6;
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE letters_marshal(IMarshal *this_, IStream *s, REFIID iid, void *object, DWORD context, void *data, DWORD flags)
{
    (void)this_;
    printf("    MarshalInterface %s, %s, %lu, %s, %lu\n", name_of(iid), object == custom_object ? "the object" : place(object), (unsigned long)context, place(data), (unsigned long)flags);
    IStream_Write(s, "hello", 5, NULL);
    return marshal_answer;
}

static HRESULT STDMETHODCALLTYPE letters_unmarshal(IMarshal *this_, IStream *s, REFIID iid, void **out)
{
    char text[6] = { 0 };
    (void)this_;
    IStream_Read(s, text, 5, NULL);
    printf("    UnmarshalInterface %s '%s'\n", name_of(iid), text);
    return IUnknown_QueryInterface(&custom_object->face, iid, out);
}

static HRESULT STDMETHODCALLTYPE letters_release_data(IMarshal *this_, IStream *s)
{
    char text[6] = { 0 };
    (void)this_;
    IStream_Read(s, text, 5, NULL);
    printf("    ReleaseMarshalData '%s'\n", text);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE letters_disconnect(IMarshal *this_, DWORD reserved)
{
    (void)this_;
    printf("    DisconnectObject %lu\n", (unsigned long)reserved);
    return S_OK;
}

static IMarshalVtbl letters_table = { letters_query, letters_add_ref, letters_release, letters_class, letters_size, letters_marshal, letters_unmarshal, letters_release_data, letters_disconnect };
static IMarshal letters = { &letters_table };

static HRESULT STDMETHODCALLTYPE factory_query(IClassFactory *this_, REFIID iid, void **out)
{
    int known = IsEqualGUID(iid, &IID_IUnknown) || IsEqualGUID(iid, &IID_IClassFactory);
    *out = known ? this_ : NULL;
    return known ? S_OK : E_NOINTERFACE;
}

static ULONG STDMETHODCALLTYPE factory_count(IClassFactory *this_)
{
    (void)this_;
    return 1;
}

static HRESULT STDMETHODCALLTYPE factory_create(IClassFactory *this_, IUnknown *outer, REFIID iid, void **out)
{
    (void)this_;
    printf("    CreateInstance %s, %s\n", place(outer), name_of(iid));
    *out = &letters;
    IMarshal_AddRef(&letters);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE factory_lock(IClassFactory *this_, BOOL lock)
{
    (void)this_;
    (void)lock;
    return S_OK;
}

static IClassFactoryVtbl factory_table = { factory_query, factory_count, factory_count, factory_create, factory_lock };
static IClassFactory letters_factory = { &factory_table };
