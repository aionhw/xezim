//! IEEE 1800-2023 §7.4.5 / §7.5 / §18.4 / §21.2.1.7: a class member with a
//! dynamic or queue outer dimension over unpacked rows (`T a[][N]`,
//! `T a[][N][M]`, `T a[$][N]`, `T a[][]`). The member was a dynamic array
//! of scalars: `o.raw[0][1] = 9` wrote nothing, `d[1] = new[3]` left one
//! scalar, `%p` printed scalars, the copy constructor dropped the rows, and
//! a constraint on a row element could not be solved (#576 section B).

use std::path::Path;
use std::process::Command;

#[test]
fn dynamic_members_over_unpacked_rows() {
    let test_file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/classes/nested_dyn_members.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--simulate")
        .arg("-s")
        .arg("tb")
        .arg("--no-cache")
        .arg(test_file.to_str().unwrap())
        .output()
        .expect("Failed to execute xezim");
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!combined.contains("CHECK_FAIL"), "{combined}");
    assert!(combined.contains("TEST_PASS"), "no TEST_PASS:\n{combined}");
}

/// §8.25, §18.4. The class parameter resolves per object, even with a
/// same-named module parameter. A foreach index shadows it in the loop.
#[test]
fn multidimensional_indices_use_the_active_specialization() {
    super::check_output::check(
        r#"
class row #(int N = 2);
  rand bit [15:0] a[][N];
  constraint values {
    a.size() == 1;
    a[0][N-1] == 16'hcafe;
    a[0][0] == 7;
  }
endclass
class grid #(int N = 3);
  rand bit [7:0] a[][N];
  constraint values {
    a.size() == 1;
    foreach (a[i,N]) a[i][N] == N + 11;
  }
endclass
module top;
  localparam int N = 1;
  row #() x = new();
  row #(4) y = new();
  grid #() g = new();
  initial begin
    int ok1, ok2, bad;
    ok1 = x.randomize();
    ok2 = y.randomize();
    $display("%0d %0d %h %h %h %h", ok1, ok2, x.a[0][0], x.a[0][1], y.a[0][0], y.a[0][3]);
    bad = y.randomize() with { a[0][3] == 12; };
    $display("conflict %0d", bad);
    ok1 = g.randomize();
    $display("row %0d %0d %0d %0d", ok1, g.a[0][0], g.a[0][1], g.a[0][2]);
  end
endmodule
"#,
        &["1 1 0007 cafe 0007 cafe", "conflict 0", "row 1 11 12 13"],
    );
}
