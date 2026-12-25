//! Every expected value was measured on Windows.

use super::entries::{Change, Mode, change};
use super::{access, accounts, acl, privilege, sddl, sid};
use crate::security::descriptor::Descriptor;

/// S-1-5-21-1-2-3
fn machine() -> Vec<u8> {
    sid::new(5, &[21, 1, 2, 3])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn named(name: &str) -> Vec<u8> {
    sddl::parse_sid(name, &machine()).unwrap()
}

#[test]
fn sids_as_text() {
    assert_eq!(hex(&sid::parse("S-1-5-32-544").unwrap()), "01020000000000052000000020020000");
    for (text, shown) in [
        ("s-1-5-32-544", "S-1-5-32-544"),
        ("S-1-5-4294967296", "S-1-5-4294967295"),
        ("S-1-0x010203040506-7", "S-1-0x10203040506-7"),
        ("S-1-0x5-7", "S-1-5-7"),
        ("S-1-4294967296-1", "S-1-0x100000000-1"),
        ("S-1-05-01", "S-1-5-1"),
        ("S-1-5-0x20", "S-1-5-32"),
    ] {
        assert_eq!(sid::format(&sid::parse(text).unwrap()), shown);
    }
    for text in ["", "S-1-5", "S-1-", "S-1-5-32-", " S-1-1-0", "S-1-1-0 ", "xx", "S-1-5-1-2-3-4-5-6-7-8-9-10-11-12-13-14-15-16"] {
        assert_eq!(sid::parse(text), None, "{text}");
    }
    assert_eq!(sid::format(&named("LA")), "S-1-5-21-1-2-3-500");
    assert_eq!(sid::format(&sid::well_known(26, None).unwrap()), "S-1-5-32-544");
    assert_eq!(sid::format(&sid::well_known(39, Some(&machine())).unwrap()), "S-1-5-21-1-2-3-501");
    assert_eq!(sid::well_known(39, None), None);
    assert_eq!(sid::well_known(21, None), None);
}

#[test]
fn views_check() {
    let sid = named("BA");
    assert_eq!(sid::view(&sid), Some(&sid[..]));
    assert_eq!(sid::view(&sid[..15]), None);
    assert_eq!(sid::view(&[1, 16, 0, 0, 0, 0, 0, 5]), None);
    let mut list = acl::build(&[acl::ace(acl::ALLOWED, 0, 1, &sid)]).unwrap();
    assert!(acl::view(&list).is_some());
    list[4] = 2;
    assert!(acl::view(&list).is_none(), "an entry beyond the end");
}

#[test]
fn lists_end_at_64_kib() {
    let entry = acl::ace(acl::ALLOWED, 0, 1, &named("BA"));
    let most = (usize::from(u16::MAX) - acl::HEADER) / entry.len();
    assert_eq!(acl::view(&acl::build(&vec![&entry; most]).unwrap()).map(|a| acl::aces(a).count()), Some(most));
    assert_eq!(acl::build(&vec![&entry; most + 1]), None);
}

#[test]
fn lists_change_in_place() {
    let world = named("WD");
    let mut list = Vec::from(acl::header(52, 2));
    list.resize(52, 0);
    let entry = |mask| acl::ace(acl::ALLOWED, 0, mask, &world);
    assert_eq!(acl::insert(&mut list, usize::MAX, 2, &entry(1)), Ok(()));
    assert_eq!(acl::insert(&mut list, 0, 4, &entry(2)), Ok(()));
    assert_eq!(acl::insert(&mut list, 0, 2, &entry(3)), Err(acl::Error::Full));
    assert_eq!(acl::insert(&mut list, 0, 2, &entry(3)[..9]), Err(acl::Error::Parameter));
    assert_eq!(acl::aces(&list).map(|a| a.mask()).collect::<Vec<_>>(), [2, 1]);
    assert_eq!((list[0], acl::used(&list)), (4, Some(48)));
    assert_eq!(acl::remove(&mut list, 0), Ok(()));
    assert_eq!(acl::remove(&mut list, 1), Err(acl::Error::Parameter));
    assert_eq!(acl::aces(&list).map(|a| a.mask()).collect::<Vec<_>>(), [1]);
}

#[test]
fn descriptors_as_text() {
    for (text, shown) in [
        ("O:BAG:SYD:P(A;;FA;;;SY)(A;OICI;GRGX;;;BU)", "O:BAG:SYD:P(A;;FA;;;SY)(A;OICI;GXGR;;;BU)"),
        ("D:(A;;0x1f01ff;;;WD)", "D:(A;;FA;;;WD)"),
        ("S:(ML;;NW;;;LW)", "S:(ML;;NW;;;LW)"),
        ("D:(A;;FR;;;WD)S:(AU;SAFA;FA;;;WD)", "D:(A;;FR;;;WD)S:(AU;SAFA;FA;;;WD)"),
        ("D:PAI(A;OICIIOID;FX;;;CO)", "D:PAI(A;OICIIOID;FX;;;CO)"),
        ("O:S-1-5-32-544", "O:BA"),
        ("O:S-1-5-32-544D:", "O:BAD:"),
        ("", ""),
        ("D:NO_ACCESS_CONTROL", "D:NO_ACCESS_CONTROL"),
        ("O:BAD:PNO_ACCESS_CONTROL", "O:BAD:PNO_ACCESS_CONTROL"),
        ("D:P", "D:P"),
        ("D:(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;WD)", "D:(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;WD)"),
        ("D:(A;;FRFW;;;WD)", "D:(A;;0x12019f;;;WD)"),
        ("D:(A;;3;;;WD)", "D:(A;;CCDC;;;WD)"),
        ("D:(A;;010;;;WD)", "D:(A;;SW;;;WD)"),
        (" D: (a;;ga;;;wd)", "D:(A;;GA;;;WD)"),
        ("D:(A;;KRKX;;;AU)", "D:(A;;KR;;;AU)"),
        ("G:BAO:SY", "O:SYG:BA"),
        ("D:(A;;;;;WD)", "D:(A;;;;;WD)"),
        ("D:(A;OI;GA;;;WD)O:BA", "O:BAD:(A;OI;GA;;;WD)"),
        ("D:(OA;;GA;00000000-0000-0000-0000-000000000001;;WD)", "D:(OA;;GA;00000000-0000-0000-0000-000000000001;;WD)"),
        ("S:(ML;;NWNRNX;;;S-1-16-5)", "S:(ML;;NWNRNX;;;S-1-16-5)"),
        ("D:(A;;GXGWGRGA;;;BA)", "D:(A;;GAGXGWGR;;;BA)"),
        ("D:AIAR(A;;1;;;WD)", "D:ARAI(A;;CC;;;WD)"),
        ("S:P(AU;SA;GA;;;WD)", "S:P(AU;SA;GA;;;WD)"),
    ] {
        let d = sddl::parse(text, &machine()).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(sddl::format(&d, 31, &machine()).unwrap(), shown);
        let again = Descriptor::from_bytes(&d.to_bytes()).unwrap();
        assert_eq!(sddl::format(&again, 31, &machine()).unwrap(), shown);
    }
    for (text, error) in [
        ("D:(A;;GA;;;WD", 1336),
        ("X:", 87),
        ("D:(A;;ZZ;;;WD)", 1336),
        ("D:(Q;;GA;;;WD)", 1804),
        ("D:(A;;GA;;;ZZ)", 1337),
        ("d:(A;;GA;;;WD)", 87),
        ("D:(A;;GA ;;;WD)", 1336),
    ] {
        assert_eq!(sddl::parse(text, &machine()), Err(error), "{text}");
    }
}

#[test]
fn descriptors_as_bytes() {
    let bytes = |text| hex(&sddl::parse(text, &machine()).unwrap().to_bytes());
    assert_eq!(bytes("D:(A;;GA;;;WD)"), "010004800000000000000000000000001400000002001c00010000000000140000000010010100000000000100000000");
    assert_eq!(
        bytes("O:BAG:SYD:P(A;;FA;;;SY)(A;OICI;GRGX;;;BU)"),
        "0100049048000000580000000000000014000000020034000200000000001400ff011f0001010000000000051200000000031800000000a001020000000000052000000021020000\
         01020000000000052000000020020000010100000000000512000000"
    );
    assert_eq!(
        bytes("D:(A;;FR;;;WD)S:(AU;SAFA;FA;;;WD)"),
        "010014800000000000000000140000003000000002001c000100000002c01400ff011f0001010000000000010000000002001c00010000000000140089001200010100000000000100000000"
    );
}

/// The list after changes, as text.
fn changed(old: &str, changes: &[(Mode, u32, u8, &str)]) -> String {
    let mut d = sddl::parse(old, &machine()).unwrap();
    let changes: Vec<Change> = changes.iter().map(|&(mode, mask, inheritance, sid)| Change { mode, mask, inheritance, sid: named(sid) }).collect();
    d.dacl = change(d.dacl.as_deref(), &changes);
    sddl::format(&d, 4, &machine()).unwrap()
}

#[test]
fn entries_of_lists() {
    let both = "D:(D;OICI;CC;;;BA)(A;;GA;;;WD)";
    assert_eq!(changed("D:", &[(Mode::Set, 0x1000_0000, 0, "WD"), (Mode::Deny, 1, 3, "BA")]), both);
    assert_eq!(changed(both, &[(Mode::Set, 0x1000_0000, 0, "WD")]), both);
    assert_eq!(changed(both, &[(Mode::Grant, 2, 0, "WD")]), "D:(D;OICI;CC;;;BA)(A;;DCGA;;;WD)");
    let three = "D:(D;OICI;CC;;;BA)(A;;DC;;;BA)(A;;DCGA;;;WD)";
    assert_eq!(changed("D:(D;OICI;CC;;;BA)(A;;DCGA;;;WD)", &[(Mode::Grant, 2, 0, "BA")]), three);
    assert_eq!(changed(three, &[(Mode::Revoke, 2, 0, "BA")]), "D:(D;OICI;CC;;;BA)(A;;DCGA;;;WD)");
    let all = "D:(D;;CC;;;WD)(A;;DC;;;WD)(A;OICI;LC;;;WD)(A;;SW;;;BA)(A;ID;FR;;;WD)";
    assert_eq!(changed(all, &[(Mode::Set, 0x100, 3, "WD")]), "D:(A;OICI;CR;;;WD)(A;;SW;;;BA)(A;ID;FR;;;WD)");
    assert_eq!(changed(all, &[(Mode::Grant, 1, 0, "WD")]), "D:(A;;CCDC;;;WD)(A;OICI;LC;;;WD)(A;;SW;;;BA)(A;ID;FR;;;WD)");
    assert_eq!(changed("D:(D;;CCDC;;;WD)", &[(Mode::Grant, 1, 0, "WD")]), "D:(D;;DC;;;WD)(A;;CC;;;WD)");
    assert_eq!(changed("D:(D;OICI;CCDC;;;WD)", &[(Mode::Grant, 1, 0, "WD")]), "D:(D;OICI;CCDC;;;WD)(A;;CC;;;WD)");
    assert_eq!(changed("D:(A;;DC;;;WD)(D;;CC;;;WD)", &[(Mode::Grant, 0x100, 0, "BU")]), "D:(A;;DC;;;WD)(D;;CC;;;WD)(A;;CR;;;BU)");
    assert_eq!(changed("D:(A;ID;FR;;;WD)(A;;DC;;;WD)", &[(Mode::Grant, 0x100, 0, "BU")]), "D:(A;;CR;;;BU)(A;;DC;;;WD)(A;ID;FR;;;WD)");
    let inherited = "D:(D;;SW;;;BA)(A;ID;LC;;;WD)";
    assert_eq!(changed(inherited, &[(Mode::Deny, 2, 0, "WD"), (Mode::Grant, 1, 3, "BA")]), "D:(D;;DC;;;WD)(D;;SW;;;BA)(A;OICI;CC;;;BA)(A;ID;LC;;;WD)");
    let more = "D:(D;;SW;;;BA)(A;OICI;CR;;;WD)(A;ID;LC;;;WD)";
    assert_eq!(changed(inherited, &[(Mode::Grant, 0x100, 3, "WD")]), more);
    assert_eq!(changed(more, &[(Mode::Grant, 0x100, 0, "WD")]), "D:(D;;SW;;;BA)(A;;CR;;;WD)(A;OICI;CR;;;WD)(A;ID;LC;;;WD)");
}

#[test]
fn what_lists_grant() {
    /// FILE_GENERIC_READ, _WRITE, _EXECUTE, FILE_ALL_ACCESS
    const FILES: access::Mapping = [0x12_0089, 0x12_0116, 0x12_00A0, 0x1F_01FF];
    let world = named("WD");
    let ask = |list: &str, owner, asked| {
        let d = sddl::parse(list, &machine()).unwrap();
        access::check(d.dacl.as_deref(), owner, asked, FILES[3], |s| s == world)
    };
    const MOST: u32 = access::MAXIMUM_ALLOWED;
    assert_eq!(access::map(0xA000_0040, &FILES), 0x12_00E9);
    assert_eq!(ask("D:(A;;GR;;;WD)", false, 1), None, "a general right is a bit like all others");
    assert_eq!(ask("D:(A;;GR;;;WD)", false, MOST), Some(0x8000_0000));
    assert_eq!(ask("D:(A;;FR;;;WD)", false, 0x12_0089), Some(0x12_0089));
    assert_eq!(ask("D:(A;;FR;;;WD)", false, 2), None);
    assert_eq!(ask("D:(A;;FR;;;WD)", false, 0), None);
    assert_eq!(ask("D:(A;;FR;;;BA)", false, 1), None);
    assert_eq!(ask("D:", false, MOST), None);
    assert_eq!(ask("D:", true, MOST), Some(0x6_0000), "an owner may always change the list");
    assert_eq!(ask("D:", true, 0x2_0000), Some(0x2_0000));
    assert_eq!(ask("D:NO_ACCESS_CONTROL", false, 1), Some(1));
    assert_eq!(ask("D:NO_ACCESS_CONTROL", false, MOST), Some(0x1F_01FF));
    assert_eq!(ask("D:NO_ACCESS_CONTROL", false, 0), None);
    assert_eq!(ask("D:(D;;FR;;;WD)(A;;FA;;;WD)", false, 1), None);
    assert_eq!(ask("D:(D;;FR;;;WD)(A;;FA;;;WD)", false, 2), Some(2));
    assert_eq!(ask("D:(D;;FR;;;WD)(A;;FA;;;WD)", false, MOST), Some(0xD_0176));
    assert_eq!(ask("D:(A;;FA;;;WD)(D;;FR;;;WD)", false, 1), Some(1), "the first counts");
    assert_eq!(ask("D:(A;IO;FA;;;WD)", false, 1), None, "only for what is made below");
    let effective = |list: &str| {
        let d = sddl::parse(list, &machine()).unwrap();
        access::effective(d.dacl.as_deref(), |s| s == world || s == named("BU")).unwrap()
    };
    assert_eq!(effective("D:(D;;CC;;;WD)(A;;FA;;;BU)"), 0x1F_01FE);
    assert_eq!((effective("D:(A;;GA;;;WD)"), effective("D:NO_ACCESS_CONTROL")), (0, 0x3FF_FFFF));
    for refusal in ["OD;;FR;;", "OD;;FR;00000001-0002-0003-0004-000000000005;"] {
        let list = format!("D:({refusal};WD)(A;;FA;;;WD)");
        assert_eq!(ask(&list, false, 1), None, "{list}");
        assert!(!sddl::parse(&list, &machine()).unwrap().is_open(FILES[3]), "{list}");
    }
    let open = |list: &str| sddl::parse(list, &machine()).unwrap().is_open(FILES[3]);
    assert!(open("D:(A;;FA;;;WD)(A;;FR;;;BU)") && open("D:(A;OICI;GA;;;WD)") && open("D:NO_ACCESS_CONTROL"));
    assert!(!open("D:(A;;FA;;;BA)") && !open("D:(D;;CC;;;BU)(A;;GA;;;WD)") && !open("D:(A;;FR;;;WD)") && !open("D:(A;IO;FA;;;WD)"));
}

#[test]
fn accounts_have_names() {
    let of = |text: &str| accounts::by_sid(&named(text), "PC", "User").map(|a| (a.name, a.domain, a.usage));
    assert_eq!(of("BA"), Some(("Administrators", "BUILTIN", 4)));
    assert_eq!(of("WD"), Some(("Everyone", "", 5)));
    assert_eq!(of("HI"), Some(("High Mandatory Level", "Mandatory Label", 10)));
    assert_eq!(of("S-1-5-32"), Some(("BUILTIN", "BUILTIN", 3)));
    assert_eq!(of("S-1-5-32-9999"), None);
    let find = |name: &str| accounts::by_name(name, "PC", "User").map(|(s, a)| (sid::format(&s), a.usage));
    let known = |sid: &str, usage| Some((String::from(sid), usage));
    for name in ["Administrators", "administrators", "BUILTIN\\Administrators"] {
        assert_eq!(find(name), known("S-1-5-32-544", 4));
    }
    assert_eq!((find(""), find("BUILTIN")), (known("S-1-5-32", 3), known("S-1-5-32", 3)));
    assert_eq!((find("LocalSystem"), find(".\\nope"), find("BUILTIN\\SYSTEM")), (None, None, None));
    for name in ["user", "PC\\User", ".\\User"] {
        assert_eq!(find(name), Some((sid::format(&accounts::user()), 1)));
    }
    assert!(accounts::is_member(&named("BA")) && accounts::is_member(&accounts::user()));
    assert!(!accounts::is_member(&named("BG")) && !accounts::is_member(&named("HI")));
}

#[test]
fn privileges_have_numbers() {
    for (name, number) in [
        ("SeCreateTokenPrivilege", 2),
        ("SeAssignPrimaryTokenPrivilege", 3),
        ("SeShutdownPrivilege", 19),
        ("sedebugprivilege", 20),
        ("SeChangeNotifyPrivilege", 23),
        ("SeCreateSymbolicLinkPrivilege", 35),
        ("SeDelegateSessionUserImpersonatePrivilege", 36),
    ] {
        assert_eq!(privilege::number(name), Some(number));
    }
    for name in ["", "Debug", "SePrivilege", "SeDebugPrivileg\u{e9}", "SeUnsolicitedInputPrivilege"] {
        assert_eq!(privilege::number(name), None);
    }
    assert_eq!((privilege::name(20), privilege::name(1), privilege::name(37)), (Some("Debug"), None, None));
    assert_eq!(privilege::numbers(privilege::DEFAULT).collect::<Vec<_>>(), [23, 29, 30]);
}
