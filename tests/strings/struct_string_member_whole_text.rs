//! §6.16, §7.2: a `string` member of an unpacked struct keeps its whole text
//! whichever way it is stored: the member of an array, queue or dynamic-array
//! element, of a class property, of a local or a formal, a non-blocking
//! write, a copy, and a struct that travels by value (a result, an actual, a
//! read of a property, a mailbox, a locator). Each path cut a text longer
//! than the 1024-bit placeholder of the dynamic type to its last 128
//! characters. Issue #1653 (reported by git-hevangel, whose self-checking
//! designs these are; in this copy of the first one the struct `t` is declared
//! at module scope instead of in the initial block, see the module comment
//! there). The reference simulator prints `PASS` for every check of the four
//! designs (and of the fifth, `procblock.sv`, which puts the struct INSIDE an
//! `initial` block, the one store path the change note lists as left).

use std::process::Command;

/// Run `src` (top module `top`) with `env` and return its stdout.
fn run(tag: &str, src: &str, env: &[(&str, &str)]) -> String {
    let dir = std::env::temp_dir().join(format!(
        "xezim_{}_{}_{}",
        "strmember",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("top.sv");
    std::fs::write(&sv, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd
        .args(["--no-cache", "-s", "top"])
        .arg(&sv)
        .current_dir(&dir)
        .output()
        .expect("failed to run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    text
}

/// Every check of a self-checking design prints `PASS`, `checks` of them,
/// and the summary line reports no failure — in every method tier.
fn check_all_pass(tag: &str, src: &str, checks: usize) {
    for (mode, env) in [
        ("default", &[][..]),
        ("tier0", &[("XEZIM_METHOD_TIER", "0")][..]),
        ("interp", &[("XEZIM_COMPILE_METHODS", "0")][..]),
    ] {
        let out = run(&format!("{tag}_{mode}"), src, env);
        let fails: Vec<&str> = out.lines().filter(|l| l.starts_with("FAIL")).collect();
        assert!(fails.is_empty(), "{tag} ({mode}):\n{}", fails.join("\n"));
        let passes = out.lines().filter(|l| l.starts_with("PASS ")).count();
        assert_eq!(passes, checks, "{tag} ({mode}):\n{out}");
        let summary = format!("SUMMARY 0 of {checks} checks failed");
        assert!(out.contains(&summary), "{tag} ({mode}):\n{out}");
    }
}

/// Array elements, class properties, locals and formals, copies, another
/// instance and by-value structs (57 checks).
#[test]
fn string_members_keep_whole_text_in_every_store() {
    check_all_pass(
        "stores",
        include_str!("struct_string_member/struct_string_member.sv"),
        57,
    );
}

/// A mailbox, `find ... with`, `insert`, assignment patterns, a `typedef` of
/// `string` as the member type and a dynamic array of strings as a member
/// (11 checks).
#[test]
fn string_members_keep_whole_text_through_collections() {
    check_all_pass(
        "collections",
        include_str!("struct_string_member/struct_string_member_collections.sv"),
        11,
    );
}

/// Non-blocking writes to a string member (3 checks).
#[test]
fn nonblocking_string_member_write_keeps_whole_text() {
    check_all_pass(
        "nba",
        include_str!("struct_string_member/struct_string_member_nba.sv"),
        3,
    );
}

/// A 2000-character text through a queue element, a class property, a
/// by-value result and copies, and the stores of class methods past the call
/// count at which they are compiled.
#[test]
fn very_long_text_and_hot_methods_keep_whole_text() {
    let src = include_str!("struct_string_member/long_and_hot.sv");
    for (mode, env) in [
        ("default", &[][..]),
        ("interp", &[("XEZIM_COMPILE_METHODS", "0")][..]),
    ] {
        let out = run(&format!("long_{mode}"), src, env);
        assert!(out.contains("LONG 2000 0"), "{mode}:\n{out}");
        assert!(out.contains("HOT 0"), "{mode}:\n{out}");
    }
}

/// A string member of an unpacked struct declared INSIDE a procedural block
/// keeps its whole text (8 checks). The struct's leaves live in the name-keyed
/// signal copy only, the store path the other designs do not reach.
#[test]
fn procedural_block_string_member_keeps_whole_text() {
    check_all_pass(
        "procblock",
        include_str!("struct_string_member/procblock.sv"),
        8,
    );
}
