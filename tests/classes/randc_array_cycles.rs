//! IEEE 1800-2023 §18.4.2: every element of a `randc` array goes through all
//! its values before one repeats, also under constraints.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// Each element meets every value that the constraints leave exactly once in
/// a cycle.
#[test]
fn constrained_elements_cycle() {
    let got = lines(
        r#"
module top;
  typedef enum bit [3:0] {A = 2, B = 5, D = 9} e_t;
  class C;
    randc bit [2:0] a[3]; randc bit signed [2:0] s[2]; randc bit [1:0] m[2][2]; randc e_t e[2]; randc bit [2:0] d[];
    constraint k { foreach (a[i]) a[i] inside {1, 3, 5, 6}; foreach (s[i]) s[i] < 0; foreach (d[i]) d[i] < 4; }
    function new(); d = new[2]; endfunction
  endclass
  C c = new; int bad = 0, fail = 0;
  initial begin
    repeat (5) begin
      bit [7:0] sa[3], ss[2], sm[2][2], sd[2]; sa = '{default: 0}; ss = '{default: 0}; sm = '{default: 0}; sd = '{default: 0};
      repeat (4) begin
        if (!c.randomize()) fail++;
        foreach (sa[i]) begin if (sa[i][c.a[i]] || !(c.a[i] inside {1, 3, 5, 6})) bad++; sa[i][c.a[i]] = 1; end
        foreach (ss[i]) begin if (ss[i][3'(c.s[i])] || c.s[i] >= 0) bad++; ss[i][3'(c.s[i])] = 1; end
        foreach (sm[i, j]) begin if (sm[i][j][c.m[i][j]]) bad++; sm[i][j][c.m[i][j]] = 1; end
        foreach (sd[i]) begin if (sd[i][c.d[i]] || c.d[i] > 3) bad++; sd[i][c.d[i]] = 1; end
        foreach (c.e[i]) if (!(c.e[i] inside {A, B, D})) bad++;
      end
    end
    $display("T|%0d %0d", fail, bad);
  end
endmodule
"#,
    );
    assert_eq!(got, ["0 0"]);
}

/// An order over the elements is met on every call.
#[test]
fn elements_that_depend_on_each_other() {
    let got = lines(
        r#"
module top;
  class C; randc bit [2:0] a[3]; constraint k { foreach (a[i]) if (i > 0) a[i] > a[i-1]; } endclass
  class S; randc bit [2:0] a[3]; rand bit [2:0] m; constraint k { a.sum() with (int'(item)) == 9; foreach (a[i]) a[i] <= m; } endclass
  C c = new; S s = new; int bad = 0;
  initial begin
    repeat (30) begin
      if (!c.randomize() || !(c.a[0] < c.a[1] && c.a[1] < c.a[2])) bad++;
      if (!s.randomize() || int'(s.a[0]) + s.a[1] + s.a[2] != 9 || s.a[0] > s.m || s.a[1] > s.m || s.a[2] > s.m) bad++;
    end
    $display("T|%0d", bad);
  end
endmodule
"#,
    );
    assert_eq!(got, ["0"]);
}
