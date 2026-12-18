//! §18.5 — a disjunction over one rand variable in a class that also has an
//! unrelated constraint block. `(sk < 1) || (sk == 0)` is UVM 1.2's
//! `pick_sequence` constraint (`(seq_kind < num_sequences()) ||
//! (seq_kind == 0)`) once a sequence library is present. The disjunction
//! never narrowed `sk` while both alternatives were open, so the search drew
//! `sk` from its whole 32-bit range and refuted it one value at a time
//! until it gave up, and randomize() returned 0 for the whole class.

use xezim::simulate;

const SRC: &str = r#"
class a;
  rand int unsigned sk;
  rand int n, m;
  constraint p { (sk < 1) || (sk == 0); }
  constraint t { n > m; m > 1; n inside {16, 32}; }
endclass
class b;
  rand int unsigned k;
  rand int n, m;
  constraint p { (k inside {[10:12]}) || (k == 100) || (k > 32'hffff_fff0); }
  constraint t { n > m; m > 1; n inside {16, 32}; }
endclass
class c;
  rand int unsigned k;
  rand int n;
  constraint p { (k < 3) || (k == 7); }
  constraint q { k != 7; k != 0; k != 1; }
  constraint t { n inside {[1:4]}; }
endclass
module top;
  a x; b y; c z; int ok, good;
  initial begin
    x = new; y = new; z = new;
    repeat (20) begin
      ok += x.randomize();
      if (x.sk == 0 && x.n > x.m && x.m > 1 && x.n inside {16, 32}) good++;
    end
    $display("a: ok %0d/20 good %0d/20", ok, good);
    ok = 0; good = 0;
    repeat (20) begin
      ok += y.randomize();
      if ((y.k inside {[10:12]} || y.k == 100 || y.k > 32'hffff_fff0) && y.n > y.m) good++;
    end
    $display("b: ok %0d/20 good %0d/20", ok, good);
    ok = 0; good = 0;
    repeat (20) begin
      ok += z.randomize();
      if (z.k == 2 && z.n inside {[1:4]}) good++;
    end
    $display("c: ok %0d/20 good %0d/20", ok, good);
  end
endmodule
"#;

#[test]
fn disjunction_next_to_unrelated_block_solves() {
    let out: Vec<String> = simulate(SRC, 1000)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect();
    assert_eq!(
        out,
        vec![
            "a: ok 20/20 good 20/20",
            "b: ok 20/20 good 20/20",
            "c: ok 20/20 good 20/20",
        ],
        "{out:?}"
    );
}
