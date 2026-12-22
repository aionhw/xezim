//! §7.4.1, §7.2.1, §7.4.6, §11.5.1: stores to a member of a selected
//! element of a packed array of packed structs (`next[i].cause = v`), as a
//! register file with one struct per thread updates them. Such a store had no
//! lowering: the elements are structs, so the array's packed dimensions stop
//! at the element, and the statement, with any loop around it, ran on the
//! interpreter (`blocking_target_member_access`, `nba_member_access`).
//!
//! The targets have descending, ascending and offset ranges, nested and
//! signed members given narrower signed values, 2-state members, a 64-bit
//! index, constant indices whose width matters (`w8[P+3'd1]` wraps at 3
//! bits, `w8[P+1]` does not, an x localparam), a child with its own `d`, a
//! top-level `d`, and a forced variable; blocking and nonblocking. The
//! in-range rows (s0 to s3) are Verilator 5.046's, except that the module's
//! own `sh`, hidden by the named block's and never written, is x here and 0
//! in that 2-state simulator. Indices outside the range or with x/z bits
//! write nothing (§7.4.6), and 2-state members store x/z as 0 (§6.11.2),
//! as the interpreter does. `pems_slow` and `pems_shadow` hold the shapes
//! that stay interpreted (a bit or part of a member, a struct mixing 4-state
//! and 2-state members, a frame-local array); every other module must
//! compile its member stores.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn packed_elem_member_stores_compile_and_match() {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/perf/packed_elem_member_store.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "pems_check",
            source.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_FALLBACK_SITES", "1")
        .output()
        .expect("run packed element member store workload");

    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success(),
        "packed element member store workload failed:\n{text}"
    );
    let expected = [
        "s0: d=c555555505 a=5550555555 o=5555554555 w8=000000000000000000000000090e00000000a000",
        "s0: dn=0aaaa04505 f=0000004000 sh=xxxxxxxxxx/fffff63fff bs=5a5a/a5bf cm=245a513a5a",
        "s0: leaf=aaaaaa6aaa slow=5555551555/0aaaa2aaaa/156 top=0123456789",
        "s1: d=5ddfdc5555 a=555555d5fd o=5c55555555 w8=000009000000000000000000000e00000000a000",
        "s1: dn=0cdfd0aaaa f=0c00004000 sh=xxxxxxxxxx/63ffffffff bs=da5a/bfa5 cm=245a513a5a",
        "s1: leaf=a6aaaaaaaa slow=5155555555/2aaaa0aaaa/2ca top=0123456789",
        "s2: d=55555c9101 a=5950155555 o=5555558555 w8=000000000000000900000000000e00000000a000",
        "s2: dn=0aaaa08101 f=3c3c33c3c3 sh=xxxxxxxxxx/fffff63fff bs=5a9a/a5bf cm=245a513a5a",
        "s2: leaf=aaaaaa6aaa slow=5555551555/0aaaa2aaaa/156 top=0123456789",
        "s3: d=cb20255555 a=555555b502 o=5a55555555 w8=000000000090000000000000000e00000000a000",
        "s3: dn=0a2020aaaa f=3a3c33c3c3 sh=xxxxxxxxxx/63ffffffff bs=ba5a/bfa5 cm=dba5aec5a5",
        "s3: leaf=a6aaaaaaaa slow=5155555555/2aaaa0aaaa/2ca top=0123456789",
        "s4: d=5555555555 a=5555555555 o=5555555555 w8=000000000000000000000000000e00900000a000",
        "s4: dn=0aaaa0aaaa f=3a3c33c3c3 sh=xxxxxxxxxx/ffffffffff bs=5a5a/a5a5 cm=dba5aec5a5",
        "s4: leaf=aaaaaaaaaa slow=5555555555/0aaaa0aaaa/14a top=0123456789",
        "s5: d=5555555555 a=5555555555 o=5555555555 w8=900000000000000000000000000e00000000a000",
        "s5: dn=0aaaa0aaaa f=3a3c33c3c3 sh=xxxxxxxxxx/ffffffffff bs=5a5a/a5a5 cm=dba5aec5a5",
        "s5: leaf=aaaaaaaaaa slow=5555555555/0aaaa0aaaa/14a top=0123456789",
        "s6: d=5555555555 a=5555555555 o=5555555555 w8=000000000000000000009000000e00000000a000",
        "s6: dn=0aaaa0aaaa f=3a3c33c3c3 sh=xxxxxxxxxx/ffffffffff bs=5a5a/a5a5 cm=dba5aec5a5",
        "s6: leaf=aaaaaaaaaa slow=5555555555/0aaaa0aaaa/14a top=0123456789",
        "s7: d=5555553303 a=5350355555 o=5555552555 w8=000000000000000000000000000e00900000a000",
        "s7: dn=0aaaa02303 f=3a3c3323c3 sh=xxxxxxxxxx/fffff63fff bs=5a5a/a5aa cm=dba5aec5a5",
        "s7: leaf=aaaaaa6aaa slow=5555551555/0aaaa2aaaa/155 top=0123456789",
        "PACKED_ELEM_MEMBER_STORE_DONE",
    ];
    for line in expected {
        assert!(
            text.lines().any(|l| l == line),
            "missing `{line}` in packed element member store output:\n{text}"
        );
    }
    let fallbacks: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("[FALLBACK]") && l.contains("member_access"))
        .filter(|l| !l.contains("scope=u.u_slow") && !l.contains("scope=u.u_sh"))
        .collect();
    assert!(
        fallbacks.is_empty(),
        "a packed element member store fell back to the interpreter:\n{}",
        fallbacks.join("\n")
    );
}
