//! Paths, names, copies' names.

use crate::paths::*;

#[test]
fn joining_and_splitting() {
    assert_eq!(join("C:\\", "a"), "C:\\a");
    assert_eq!(join("C:\\a", "b.txt"), "C:\\a\\b.txt");
    assert_eq!(parent("C:\\a\\b").as_deref(), Some("C:\\a"));
    assert_eq!(parent("C:\\a").as_deref(), Some("C:\\"));
    assert_eq!(parent("C:\\a\\").as_deref(), Some("C:\\"));
    assert_eq!(parent("C:\\"), None);
    assert_eq!(file_name("C:\\a\\b.txt"), "b.txt");
    assert_eq!(file_name("C:\\a\\"), "a");
    assert_eq!(file_name("C:\\"), "C:");
    assert_eq!(quote("C:\\a b\\c"), "\"C:\\a b\\c\"");
    assert_eq!(quote("C:\\ab"), "C:\\ab");
}

#[test]
fn command_line_arguments() {
    assert_eq!(first_argument("\"C:\\a b\\c.png\" extra").as_deref(), Some("C:\\a b\\c.png"));
    assert_eq!(first_argument("  C:\\x.png  more").as_deref(), Some("C:\\x.png"));
    assert_eq!(first_argument("\"unterminated"), Some("unterminated".into()));
    assert_eq!(first_argument("   "), None);
}

#[test]
fn typed_paths() {
    let n = |t: &str, b: Option<&str>| normalize(t, b);
    assert_eq!(n("c:", None).as_deref(), Some("C:\\"));
    assert_eq!(n(" \"c:/ctests//pictures/\" ", None).as_deref(), Some("C:\\ctests\\pictures"));
    assert_eq!(n("C:\\a\\..\\b\\.\\c", None).as_deref(), Some("C:\\b\\c"));
    assert_eq!(n("C:\\..\\..", None).as_deref(), Some("C:\\"));
    assert_eq!(n("pics", Some("C:\\x")).as_deref(), Some("C:\\x\\pics"));
    assert_eq!(n("..\\z", Some("C:\\x\\y")).as_deref(), Some("C:\\x\\z"));
    assert_eq!(n("\\y", Some("D:\\x")).as_deref(), Some("D:\\y"));
    assert_eq!(n("pics", None), None);
    assert_eq!(n("1:\\x", None), None);
}

#[test]
fn inside_and_same() {
    assert!(is_within("C:\\a\\b", "C:\\a"));
    assert!(is_within("c:\\A\\b", "C:\\a\\"));
    assert!(is_within("C:\\a", "C:\\a"));
    assert!(!is_within("C:\\ab", "C:\\a"));
    assert!(is_within("C:\\a", "C:\\"));
    assert!(same("C:\\A\\", "c:\\a"));
    assert!(!same("C:\\a", "C:\\a\\b"));
}

#[test]
fn names() {
    assert_eq!(valid_name("  Trips  ").as_deref(), Ok("Trips"));
    assert_eq!(valid_name("notes. . ").as_deref(), Ok("notes"));
    assert!(valid_name("").is_err());
    assert!(valid_name(" . ").is_err());
    for bad in ["a/b", "a\\b", "a:b", "a*", "a?", "\"a\"", "<a>", "a|b", "a\u{7}"] {
        assert!(valid_name(bad).is_err(), "{bad:?}");
    }
    assert!(valid_name(&"x".repeat(256)).is_err());
    assert!(valid_name(&"x".repeat(255)).is_ok());
}

#[test]
fn names_of_copies_and_new_folders() {
    let taken = ["a - Copy.txt", "a - Copy (2).txt", "New folder", "dir - Copy"];
    let exists = |n: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(n));
    assert_eq!(copy_name("a.txt", false, exists), "a - Copy (3).txt");
    assert_eq!(copy_name("b.tar.gz", false, exists), "b.tar - Copy.gz");
    assert_eq!(copy_name("README", false, exists), "README - Copy");
    assert_eq!(copy_name("dir", true, exists), "dir - Copy (2)");
    assert_eq!(copy_name("v1.5", true, exists), "v1.5 - Copy");
    assert_eq!(new_folder_name(exists), "New folder (2)");
    assert_eq!(new_folder_name(|_| false), "New folder");
}
