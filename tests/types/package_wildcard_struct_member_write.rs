//! IEEE 1800-2023 §26.3, §7.2: a member write through a wildcard-imported
//! package variable of an unpacked struct type reaches the variable.
//!
//! The wildcard import registered a packed bit layout for the struct, so
//! `sv.x = 6` spliced the value into the whole-variable signal while every
//! read used the member signals: the write was lost. Explicit imports and
//! the qualified `pkg::sv.x` were not affected. Tracks aionhw/xezim-core#359.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

const PKG: &str = r#"
package pkg;
  typedef struct { int x; int y; } st_t;
  typedef struct packed { logic [7:0] hi; logic [7:0] lo; } pst_t;
  typedef union { int i; int j; } un_t;
  st_t sv = '{5, 3};
  st_t sn;
  pst_t psv = 16'h0503;
  un_t uv;
endpackage
"#;

fn run(body: &str) -> Vec<String> {
    output(&format!(
        "{PKG}\nmodule top;\n  import pkg::*;\n  initial begin\n{body}\n  end\nendmodule\n"
    ))
}

#[test]
fn member_write_with_initializer() {
    let out = run(r#"sv.x = 6; $display("%0d %0d", sv.x, sv.y);"#);
    assert_eq!(out, ["6 3"], "{out:?}");
}

#[test]
fn member_write_without_initializer() {
    let out = run(r#"sn.x = 6; $display("%0d", sn.x);"#);
    assert_eq!(out, ["6"], "{out:?}");
}

#[test]
fn compound_and_increment_member_writes() {
    let out = run(r#"sv.y += 4; sv.x++; $display("%0d %0d", sv.x, sv.y);"#);
    assert_eq!(out, ["6 7"], "{out:?}");
}

#[test]
fn member_write_after_whole_assignment() {
    let out = run(r#"sv = '{9, 8}; sv.x = 1; $display("%0d %0d", sv.x, sv.y);"#);
    assert_eq!(out, ["1 8"], "{out:?}");
}

#[test]
fn qualified_write_with_a_wildcard_import_in_scope() {
    let out = run(r#"pkg::sv.x = 2; $display("%0d %0d", sv.x, pkg::sv.x);"#);
    assert_eq!(out, ["2 2"], "{out:?}");
}

#[test]
fn packed_struct_and_union_members_still_work() {
    let out = run(
        r#"psv.hi = 8'd6; uv.i = 7; $display("%0d %0d %0d", psv.hi, psv.lo, uv.j);"#,
    );
    assert_eq!(out, ["6 3 7"], "{out:?}");
}
