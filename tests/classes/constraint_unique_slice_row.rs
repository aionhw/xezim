//! §18.5.5 — a `unique {…}` list names the elements of each array it holds,
//! however that array is written: a constant part-select of an unpacked array
//! (`[a:b]`, `[a+:w]`, `[a-:w]`) stands for the elements it selects, and a
//! multi-dimensional array indexed in fewer dimensions than it has (a row,
//! `m[i]`) stands for every element of that row (§7.4.5, §7.4.6).

use xezim::simulate;

fn u(sim: &xezim::compiler::Simulator, n: &str) -> u64 {
    sim.get_signal(n)
        .or_else(|| sim.get_signal(&format!("tb.{}", n)))
        .unwrap_or_else(|| panic!("signal not found: {}", n))
        .to_u64()
        .unwrap()
}

/// A slice on its own is the only member of the list, so its elements must
/// be distinct from each other. An indexed part-select `[2+:4]` covers 2..5
/// and `[6-:2]` covers 5..6; reading the width as the upper bound covered
/// 2..4, and a lone slice was left unconstrained altogether.
#[test]
fn unique_lone_slice_of_each_kind() {
    const SRC: &str = r#"
class C;
  rand bit [2:0] up[8];
  rand bit [2:0] down[8];
  rand bit [2:0] fixed[8];
  constraint c_up    { unique {up[2+:4]}; }
  constraint c_down  { unique {down[6-:2]}; }
  constraint c_fixed { unique {fixed[5:3]}; }
endclass

module tb;
  int failures = 0;
  initial begin
    C c = new();
    repeat (100) begin
      if (c.randomize() != 1) failures++;
      for (int i = 2; i <= 5; i++)
        for (int j = i + 1; j <= 5; j++)
          if (c.up[i] == c.up[j]) failures++;
      if (c.down[5] == c.down[6]) failures++;
      for (int i = 3; i <= 5; i++)
        for (int j = i + 1; j <= 5; j++)
          if (c.fixed[i] == c.fixed[j]) failures++;
    end
  end
endmodule
"#;
    let sim = simulate(SRC, 200_000).expect("simulate failed");
    assert_eq!(
        u(&sim, "failures"),
        0,
        "§18.5.5: a lone constant slice in a unique list makes its elements distinct"
    );
}

/// A `+:` slice next to a scalar covers the elements the select names, from
/// the base up: `arr[2+:3]` is arr[2], arr[3] and arr[4]. Read as `[2:3]` it
/// left arr[4] out.
#[test]
fn unique_indexed_slice_with_scalar() {
    const SRC: &str = r#"
class C;
  rand bit [1:0] s;
  rand bit [1:0] arr[6];
  constraint c { unique {s, arr[2+:3]}; }
endclass

module tb;
  int failures = 0;
  initial begin
    C c = new();
    repeat (100) begin
      if (c.randomize() != 1) failures++;
      // Four 2-bit values, all distinct: together they are 0..3.
      if (c.s == c.arr[2] || c.s == c.arr[3] || c.s == c.arr[4]) failures++;
      if (c.arr[2] == c.arr[3] || c.arr[2] == c.arr[4] || c.arr[3] == c.arr[4])
        failures++;
    end
  end
endmodule
"#;
    let sim = simulate(SRC, 200_000).expect("simulate failed");
    assert_eq!(
        u(&sim, "failures"),
        0,
        "§18.5.5: an indexed part-select in a unique list covers base..base+width-1"
    );
}

/// `foreach (m[r]) unique {m[r]};` makes each row of a 2-D array distinct, and
/// alongside a column constraint it forms a Latin square. A row of a 3-D array
/// is a 2-D sub-array: all of its elements are distinct.
#[test]
fn unique_rows_of_multidimensional_arrays() {
    const SRC: &str = r#"
class C;
  rand bit [7:0] sq[4][4];
  rand bit [7:0] cube[2][2][3];
  constraint c_sq {
    foreach (sq[r]) unique {sq[r]};
    foreach (sq[0][c]) unique {sq[0][c], sq[1][c], sq[2][c], sq[3][c]};
    foreach (sq[r, c]) sq[r][c] inside {[1:4]};
  }
  constraint c_cube {
    foreach (cube[p]) unique {cube[p]};
    foreach (cube[p, r, c]) cube[p][r][c] inside {[1:6]};
  }
endclass

module tb;
  int failures = 0;
  initial begin
    C c = new();
    repeat (50) begin
      if (c.randomize() != 1) failures++;
      for (int r = 0; r < 4; r++)
        for (int i = 0; i < 4; i++)
          for (int j = i + 1; j < 4; j++)
            if (c.sq[r][i] == c.sq[r][j] || c.sq[i][r] == c.sq[j][r]) failures++;
      for (int p = 0; p < 2; p++)
        for (int a = 0; a < 6; a++)
          for (int b = a + 1; b < 6; b++)
            if (c.cube[p][a / 3][a % 3] == c.cube[p][b / 3][b % 3]) failures++;
    end
  end
endmodule
"#;
    let sim = simulate(SRC, 400_000).expect("simulate failed");
    assert_eq!(
        u(&sim, "failures"),
        0,
        "§18.5.5: a unique list naming a row covers every element of the row"
    );
}
