//! The functions as a table, which is how programs that load the DLL
//! themselves get them. As on Windows it has version 1, and nothing where
//! later versions have more.

use crate::context::*;
use crate::packages::*;

/// SecurityFunctionTable: the version, then functions in the order of
/// sspi.h.
#[repr(C)]
pub struct Table {
    version: u32,
    functions: [*const (); 31],
}

// SAFETY: the pointers are those of functions.
unsafe impl Sync for Table {}

const NONE: *const () = core::ptr::null();

/// The table of the functions with this kind of strings. Where sspi.h says
/// Reserved3 and Reserved4 stand the two that encrypt, as on Windows.
macro_rules! table {
    ($enumerate:ident $query:ident $acquire:ident $initialize:ident $context:ident $info:ident $import:ident $add:ident) => {
        Table {
            version: 1,
            functions: [
                $enumerate as *const (),
                $query as *const (),
                $acquire as *const (),
                FreeCredentialsHandle as *const (),
                NONE,
                $initialize as *const (),
                AcceptSecurityContext as *const (),
                CompleteAuthToken as *const (),
                DeleteSecurityContext as *const (),
                ApplyControlToken as *const (),
                $context as *const (),
                ImpersonateSecurityContext as *const (),
                RevertSecurityContext as *const (),
                MakeSignature as *const (),
                VerifySignature as *const (),
                FreeContextBuffer as *const (),
                $info as *const (),
                EncryptMessage as *const (),
                DecryptMessage as *const (),
                ExportSecurityContext as *const (),
                $import as *const (),
                $add as *const (),
                NONE,
                QuerySecurityContextToken as *const (),
                EncryptMessage as *const (),
                DecryptMessage as *const (),
                NONE,
                NONE,
                NONE,
                NONE,
                NONE,
            ],
        }
    };
}

static NARROW: Table = table!(
    EnumerateSecurityPackagesA QueryCredentialsAttributesA AcquireCredentialsHandleA InitializeSecurityContextA
    QueryContextAttributesA QuerySecurityPackageInfoA ImportSecurityContextA AddCredentialsA
);
static WIDE: Table = table!(
    EnumerateSecurityPackagesW QueryCredentialsAttributesW AcquireCredentialsHandleW InitializeSecurityContextW
    QueryContextAttributesW QuerySecurityPackageInfoW ImportSecurityContextW AddCredentialsW
);

#[unsafe(no_mangle)]
pub extern "system" fn InitSecurityInterfaceA() -> *const Table {
    &NARROW
}

#[unsafe(no_mangle)]
pub extern "system" fn InitSecurityInterfaceW() -> *const Table {
    &WIDE
}
