//! Link settings of shell32.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals, by which programs import some of them.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 2002.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("SHChangeNotifyRegister", 2),
    ("SHChangeNotifyDeregister", 4),
    ("ILFindLastID", 16),
    ("ILRemoveLastID", 17),
    ("ILClone", 18),
    ("ILCloneFirst", 19),
    ("ILIsEqual", 21),
    ("ILIsParent", 23),
    ("ILFindChild", 24),
    ("ILCombine", 25),
    ("ILGetSize", 152),
    ("ILGetNext", 153),
    ("ILFree", 155),
    ("SHSimpleIDListFromPath", 162),
    ("SHCreateDirectory", 165),
    ("ILCreateFromPathA", 189),
    ("ILCreateFromPathW", 190),
    ("SHFree", 195),
    ("SHAlloc", 196),
    ("CommandLineToArgvW", 273),
    ("DragAcceptFiles", 287),
    ("DragFinish", 288),
    ("DragQueryFileA", 290),
    ("DragQueryFileW", 292),
    ("DragQueryPoint", 293),
    ("ExtractIconA", 299),
    ("ExtractIconExA", 301),
    ("ExtractIconExW", 302),
    ("ExtractIconW", 303),
    ("FindExecutableA", 304),
    ("FindExecutableW", 305),
    ("SHAddToRecentDocs", 318),
    ("SHAppBarMessage", 319),
    ("SHBindToParent", 325),
    ("SHBrowseForFolderA", 327),
    ("SHBrowseForFolderW", 328),
    ("SHChangeNotify", 329),
    ("SHCreateAssociationRegistration", 333),
    ("SHCreateDirectoryExA", 339),
    ("SHCreateDirectoryExW", 340),
    ("SHCreateItemFromIDList", 342),
    ("SHCreateItemFromParsingName", 343),
    ("SHCreateItemInKnownFolder", 345),
    ("SHFileOperationA", 487),
    ("SHFileOperationW", 488),
    ("SHFreeNameMappings", 490),
    ("SHGetDesktopFolder", 493),
    ("SHGetFileInfoA", 499),
    ("SHGetFileInfoW", 500),
    ("SHGetFolderLocation", 501),
    ("SHGetFolderPathA", 502),
    ("SHGetFolderPathAndSubDirA", 503),
    ("SHGetFolderPathAndSubDirW", 504),
    ("SHGetFolderPathW", 506),
    ("SHGetKnownFolderIDList", 513),
    ("SHGetKnownFolderItem", 514),
    ("SHGetKnownFolderPath", 515),
    ("SHGetMalloc", 517),
    ("SHGetNameFromIDList", 518),
    ("SHGetPathFromIDListA", 528),
    ("SHGetPathFromIDListW", 530),
    ("SHGetPropertyStoreForWindow", 531),
    ("SHGetSpecialFolderLocation", 535),
    ("SHGetSpecialFolderPathA", 536),
    ("SHGetSpecialFolderPathW", 537),
    ("SHGetStockIconInfo", 538),
    ("SHOpenFolderAndSelectItems", 546),
    ("SHParseDisplayName", 549),
    ("SHQueryUserNotificationState", 554),
    ("ShellExecuteA", 574),
    ("ShellExecuteExA", 576),
    ("ShellExecuteExW", 577),
    ("ShellExecuteW", 578),
    ("Shell_NotifyIconA", 583),
    ("Shell_NotifyIconGetRect", 584),
    ("Shell_NotifyIconW", 585),
    ("SHChangeNotification_Lock", 644),
    ("SHChangeNotification_Unlock", 645),
    ("IsUserAnAdmin", 680),
    // Not Windows's.
    ("DllMain", 2100),
    ("_fltused", 2101),
    ("__CxxFrameHandler3", 2102),
];

/// Exports that are another DLL's functions of the same name.
const FORWARDED: &[(&str, &[(&str, u32)])] = &[
    (
        "shcore",
        &[
            ("GetCurrentProcessExplicitAppUserModelID", 307),
            ("SetCurrentProcessExplicitAppUserModelID", 564),
        ],
    ),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFD00000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
    for (dll, names) in FORWARDED {
        for (name, ordinal) in *names {
            println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}={dll}.{name},@{ordinal}");
        }
    }
}
