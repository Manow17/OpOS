//! Link settings of wininet.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 22000.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("GetUrlCacheEntryInfoA", 209),
    ("GetUrlCacheEntryInfoExA", 210),
    ("GetUrlCacheEntryInfoExW", 211),
    ("GetUrlCacheEntryInfoW", 212),
    ("HttpAddRequestHeadersA", 226),
    ("HttpAddRequestHeadersW", 227),
    ("HttpEndRequestA", 231),
    ("HttpEndRequestW", 232),
    ("HttpOpenRequestA", 238),
    ("HttpOpenRequestW", 239),
    ("HttpQueryInfoA", 243),
    ("HttpQueryInfoW", 244),
    ("HttpSendRequestA", 245),
    ("HttpSendRequestExA", 246),
    ("HttpSendRequestExW", 247),
    ("HttpSendRequestW", 248),
    ("InternetAttemptConnect", 258),
    ("InternetCanonicalizeUrlA", 262),
    ("InternetCanonicalizeUrlW", 263),
    ("InternetCheckConnectionA", 264),
    ("InternetCheckConnectionW", 265),
    ("InternetCloseHandle", 267),
    ("InternetCombineUrlA", 268),
    ("InternetCombineUrlW", 269),
    ("InternetConnectA", 273),
    ("InternetConnectW", 274),
    ("InternetCrackUrlA", 276),
    ("InternetCrackUrlW", 277),
    ("InternetCreateUrlA", 278),
    ("InternetCreateUrlW", 279),
    ("InternetGetConnectedState", 293),
    ("InternetGetConnectedStateEx", 294),
    ("InternetGetConnectedStateExA", 295),
    ("InternetGetConnectedStateExW", 296),
    ("InternetGetLastResponseInfoA", 302),
    ("InternetGetLastResponseInfoW", 303),
    ("InternetOpenA", 316),
    ("InternetOpenUrlA", 317),
    ("InternetOpenUrlW", 318),
    ("InternetOpenW", 319),
    ("InternetQueryDataAvailable", 320),
    ("InternetQueryOptionA", 322),
    ("InternetQueryOptionW", 323),
    ("InternetReadFile", 324),
    ("InternetReadFileExA", 325),
    ("InternetReadFileExW", 326),
    ("InternetSetOptionA", 338),
    ("InternetSetOptionW", 341),
    ("InternetSetStatusCallback", 345),
    ("InternetSetStatusCallbackA", 347),
    ("InternetSetStatusCallbackW", 348),
    ("InternetTimeFromSystemTimeA", 353),
    ("InternetTimeFromSystemTimeW", 354),
    ("InternetTimeToSystemTimeA", 356),
    ("InternetTimeToSystemTimeW", 357),
    ("InternetWriteFile", 359),
    // Not Windows's.
    ("DllMain", 22100),
    ("_fltused", 22101),
    ("__CxxFrameHandler3", 22102),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFDA0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
