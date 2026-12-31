//! §10.3.2, §23.3.3, §7.2.1, §7.4.1: a continuous assignment that writes or
//! reads a member of an element of a packed array of packed structs
//! (`assign rs[i].d = rq[i].aw.addr[15:8];`), as the lanes of a crossbar and
//! the ports of a register block do. A port connected to such a member is
//! the same assignment. None of them had a lowering, so each one ran on the
//! interpreter in every settle (`blocking_target_member_access`,
//! `Expr_MemberAccess`).
//!
//! `packed_elem_member_assigns.sv` has one-element, descending, ascending and
//! offset arrays, members of members, unpacked arrays of structs, constant
//! and variable indices, and ports that drive members of elements of an
//! array inside a struct. The values are Verilator 5.046's where every index
//! is in range and known; an out-of-range or x index reads x from a 4-state
//! element (§7.4.6) and 0 from a 2-state one.
//!
//! `packed_elem_array_members.sv` selects from an array member of such an
//! element with two indices or more (`q[i].pg[LV-1-x][z]`), which was taken
//! for an array of an instance (§23.3.2) and left to the interpreter.
//!
//! `config_formal_assigns.sv` calls functions whose formal is a packed
//! struct with 2-state and 4-state members (`f(Cfg, addr)`), which had no
//! member layout, so every call was interpreted (§7.2.1: a 2-state member
//! reads x and z as 0). It also has `Cfg.on && f(x)` with a constant left
//! operand that decides the result, so that `f` need not compile
//! (§11.4.7), and a call that uses `$clog2` of a constant (§20.8.1).
//!
//! `shared_element_drivers.sv` has pairs of assignments that drive the same
//! bits. Elaboration does not resolve these (§6.6.1), and the one that runs
//! last wins, so none of its assignments may change form.
//! `far_element_drivers.sv` has targets outside the declared range, which
//! count as such a pair too.
//! `separate_element_drivers.sv` has no such pair, though its indices are
//! sums and products with parameters, so its assignments do compile.

use std::path::PathBuf;
use std::process::Command;

/// The output of a run of `tests/perf/<file>` that lists the continuous
/// assignments with no bytecode.
fn run(file: &str) -> String {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/perf")
        .join(file);
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--no-cache", "-s", "top"])
        .arg(&source)
        .env("XEZIM_COMPILE_FAIL_STATS", "1")
        .output()
        .expect("run design");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    text
}

fn check_rows(text: &str, rows: &str) {
    for row in rows.lines() {
        assert!(
            text.lines().any(|l| l == row),
            "missing `{row}` in:\n{text}"
        );
    }
}

/// Every continuous assignment of `file` compiles, no two of them drive the
/// same bits, and it prints `rows`.
fn check(file: &str, rows: &str) {
    let text = run(file);
    check_rows(&text, rows);
    assert!(
        !text.contains("[COMPILE_FAIL_STATS]"),
        "a continuous assignment of {file} runs on the interpreter:\n{text}"
    );
}

#[test]
fn members_of_packed_elements_compile() {
    check(
        "packed_elem_member_assigns.sv",
        "\
p0: 00000 0 | 0870181c100605 000 | 1a7d481c0c0200 100 | 7843c1c3
r0: xxxx xxxx 006 xxxxxx 1 0 2 02 xx 01
p1: 2a748 0 | 0a51ba1746c1cc 000 | 0a250e0f07c3e7 111 | 628e8728
r1: xxxx 6f37 3f9 xxxxxx 1 1 b 00 xx 05
p2: 36610 0 | 0c215b8af98493 111 | 385cc399ff84cd 100 | 4d194c9d
r2: 96c9 5e6f 00c 00201b 1 1 0 fd 6c 01
p3: 02559 0 | 3070fd9e2c475c 000 | 08748184f565b4 000 | 37a435e2
r3: 8bba 4da7 3fe 002ffd 1 1 0 fb bb 01
p4: 0e441 1 | 32429f91632223 111 | 382c5f93ef269b 011 | 1276db47
r4: 1d94 xxxx 3f1 004008 1 1 0 f8 d9 01
p5: 3a309 1 | 341039891be5ea 010 | 0844159ee50782 001 | 7c8180ac
r5: xxxx xxxx 004 xxxxxx 1 1 0 06 xx 01
p6: 26252 1 | 3661e31c50a0d2 000 | 367bdb89d8c069 010 | 670c4611
r6: xxxx xxxx 3f8 xxxxxx 1 1 0 03 xx 01
PORT_MEMBER_ASSIGNS_DONE",
    );
}

#[test]
fn selects_of_array_members_of_packed_elements_compile() {
    check(
        "packed_elem_array_members.sv",
        "\
m0: ef9be9 | 1011x | 2 2 8 f | 06 03 00 02 | 2 1 2 2
m1: ef9bcb | 11111 | 2 3 8 4 | 06 05 01 02 | 3 1 1 3
m2: ef934b | 0x111 | 2 2 8 x | 0f 03 00 00 | 0 0 0 2
m3: edb34b | 01111 | 3 3 8 5 | 0f 01 01 01 | 0 1 2 2
m4: 65b34b | 0x11x | 3 X 8 x | 0f 0X 0X 0X | 0 1 1 2
m5: 65b36d | 0x11x | 3 1 8 x | 0f 00 0X 03 | 1 0 0 2
m6: 65baed | 1x11x | 3 X 8 3 | 0a 01 0X 00 | 0 0 2 2
m7: 67daed | 1x11x | 2 X 8 4 | 0a 07 0X 02 | 0 0 1 2
m8: ffdaed | 1x110 | 2 3 8 x | 0a 05 00 02 | 0 0 0 2
m9: ffdaef | 1x11x | 2 X 8 x | 0a 0X 00 0X | 0 1 2 2
m10: ffda6f | 0x11x | 2 X 8 x | 0b 0X 01 0X | 0 0 1 2
m11: fffa6f | 0x11x | 3 X 8 x | 0b 02 0X 02 | 0 0 0 2
ARRAY_MEMBERS_DONE",
    );
}

#[test]
fn calls_with_a_struct_of_both_kinds_compile() {
    check(
        "config_formal_assigns.sv",
        "\
c0: 1 1 00000000 08fd 08e0 000000101 000001000 010 1000 eff8 01
c1: 0 0 00000001 01fd 01e5 000000101 000001101 011 2d00 d2f8 01
c2: 0 0 00000002 00fd 40ea 000000101 000010010 010 4a00 b5f8 01
c3: 1 1 00000003 xxxx xxxx 000000101 000010111 011 8040 7fb8 01
c4: 0 1 00000000 08fd 08f4 000000101 111111100 010 8408 7bf0 01
c5: 0 1 00000000 xxxx xxxx 000000101 xxxxxxxxx 011 a108 5ef0 01
c6: 0 0 00000002 08fd 08fe 000000101 000000110 010 be10 41e8 01
c7: 0 0 00000003 xxxx xxxx 000000101 000001011 011 db10 24e8 01
CONFIG_FORMAL_ASSIGNS_DONE",
    );
}

#[test]
fn a_design_with_shared_bits_keeps_its_interpreted_assigns() {
    let text = run("shared_element_drivers.sv");
    check_rows(
        &text,
        "\
s0: 73 0e7f | 1829 1354 | e f | 73 73 | 73 | 60a66a8e7f
x0: 9aab | 9aab 9aab 9aab | 9aab9aab
u0: 39fdcff8297373739aab9aab9a
p0: abababababababababab
r0: ababab
s1: 35 1cfe | 1052 06a8 | c e | 35 35 | 35 | 4148d506a8
x1: b99a | b99a b99a b99a | b99ab99a
u1: 73f8d51052e73535359ab99ab9
p1: 9a9a9a9a9a9a9a9a9a9a
r1: 9a9a9a
s2: 43 0b7d | 087b 19fc | a d | 43 43 | 43 | 21ef3f887b
x2: d889 | d889 d889 d889 | d889d889
u2: 2df50f687b5b4343cf89d889d8
p2: 89898989898989898989
r2: 898989
s3: 9f 19fc | 00a4 0d50 | 8 c | 9f 9f | 9f | 0291aa13f8
x3: f778 | f778 f778 f778 | f778f778
u3: 67f27f00a4cf9f9f6a78f778f7
p3: 78787878787878787878
r3: 787878
SHARED_ELEMENT_DRIVERS_DONE",
    );
    // Twenty-three pairs, and the streaming concatenation and the pattern for
    // an array of structures, which count without a search for another driver.
    // The assignments to `d` share nothing, nor do the first parts of the
    // vectors and members, or the last assignments of `wholes`. The other
    // counts are those of a build without the lowerings this file is about.
    for count in [
        "48 drivers share bits with another one",
        " 17 Expr_MemberAccess",
        " 2 blocking_target_member_access",
        " 9 blocking_target\n",
    ] {
        assert!(text.contains(count), "missing `{count}` in:\n{text}");
    }
}

#[test]
fn drivers_far_outside_the_range_write_nothing() {
    let text = run("far_element_drivers.sv");
    check_rows(
        &text,
        "\
f0: 111000 101001 010110 011011
f1: 100011 110100 101101 000110
f2: 001110 011111 000000 101001
f3: 110001 100010 011111 010100
FAR_ELEMENT_DRIVERS_DONE",
    );
    // Three drivers in each of the four arrays.
    assert!(
        text.contains("12 drivers share bits with another one"),
        "{text}"
    );
}

#[test]
fn drivers_of_other_elements_share_nothing() {
    let text = run("separate_element_drivers.sv");
    check_rows(
        &text,
        "\
e0: fedcba98a765432102 | 89abcdef1 012345679 765432100 fedcba988 | cdef 4567 | 59def 59def 8ccef 8ccef
v0: cdef 4567 | efcd 6745 | cdef 4567 | 337bfbf360 1159d9d160 | aa 4567 00
e1: d950c8431048d159e7 | 26af37bc2 048d159e6 d950c8433 fb72ea617 | 37bc 159e | 67bbc 67bbc 2b7dc 2b7dc
v1: 37bc 159e | bc37 9e15 | 37bc 159e | 0def2f0dd9 0567a78559 | a9 159e ff
e2: f8091a2b63c4d5e766 | c3b2a1895 07f6e5d45 3c4d5e764 f8091a2b4 | a189 e5d4 | 75189 75189 ca289 ca289
v2: a189 e5d4 | 89a1 d4e5 | a189 e5d4 | 2862626852 3975353952 | 6c e5d4 00
e3: 9f49f4a950b60b60b3 | 60b60b566 0b60b60b2 9f49f4a97 f49f49f43 | 0b56 b60b | 82f56 82f56 68976 68976
v3: 0b56 b60b | 560b 0bb6 | 0b56 b60b | 02d59582cb 2d82c2ed8b | e0 b60b ff
SEPARATE_ELEMENT_DRIVERS_DONE",
    );
    assert!(!text.contains("drivers share bits"), "{text}");
}
