//! What is done with credentials and with a context. Nobody has either, so
//! every handle is an invalid one, as Windows says of a handle it did not
//! give; nothing is encrypted, signed or found genuine.

use crate::{Any, SEC_E_INVALID_HANDLE, SEC_E_UNSUPPORTED_FUNCTION};

opos_shelltext::refused! {
    SEC_E_INVALID_HANDLE => i32;
    InitializeSecurityContextA(Any, Any, *const u8, u32, u32, u32, Any, u32, Any, Any, Any, Any);
    InitializeSecurityContextW(Any, Any, *const u16, u32, u32, u32, Any, u32, Any, Any, Any, Any);
    AcceptSecurityContext(Any, Any, Any, u32, u32, Any, Any, Any, Any);
    CompleteAuthToken(Any, Any);
    ApplyControlToken(Any, Any);
    DeleteSecurityContext(Any);
    FreeCredentialsHandle(Any);
    AddCredentialsA(Any, *const u8, *const u8, u32, Any, Any, Any, Any);
    AddCredentialsW(Any, *const u16, *const u16, u32, Any, Any, Any, Any);
    QueryContextAttributesA(Any, u32, Any);
    QueryContextAttributesW(Any, u32, Any);
    QueryContextAttributesExA(Any, u32, Any, u32);
    QueryContextAttributesExW(Any, u32, Any, u32);
    SetContextAttributesA(Any, u32, Any, u32);
    SetContextAttributesW(Any, u32, Any, u32);
    QueryCredentialsAttributesA(Any, u32, Any);
    QueryCredentialsAttributesW(Any, u32, Any);
    SetCredentialsAttributesA(Any, u32, Any, u32);
    SetCredentialsAttributesW(Any, u32, Any, u32);
    ExportSecurityContext(Any, u32, Any, Any);
    ImpersonateSecurityContext(Any);
    RevertSecurityContext(Any);
    QuerySecurityContextToken(Any, Any);
    MakeSignature(Any, u32, Any, u32);
    VerifySignature(Any, Any, u32, Any);
    EncryptMessage(Any, u32, Any, u32);
    DecryptMessage(Any, Any, u32, Any);
}

opos_shelltext::refused! {
    SEC_E_UNSUPPORTED_FUNCTION => i32;
    SspiEncodeAuthIdentityAsStrings(Any, Any, Any, Any);
}

// These free identities and their strings, which nobody has got from here.
opos_shelltext::refused! {
    () => ();
    SspiFreeAuthIdentity(Any);
    SspiLocalFree(Any);
}
