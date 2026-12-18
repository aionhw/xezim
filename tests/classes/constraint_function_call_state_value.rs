//! IEEE 1800-2017 §18.5.12: a function in a constraint is called before the
//! constraints are solved and its value is a state value; rand variables
//! passed to it are solved first. The joint solver took any call of a
//! function as reading every rand member, so the relation holding it was
//! judged only once every variable was fixed. It then guessed values over
//! the full `int` range, ran out of its budget, and randomize() returned 0
//! for satisfiable sets: a chain bounded by `f(hi)`, and a class whose one
//! constraint calls a function with no rand argument (the shape of UVM's
//! `pick_sequence`, which reads `num_sequences()`) beside an unrelated
//! `n > m; m > 1; n inside {16, 32}`.

#[test]
fn function_calls_in_constraints_are_state_values() {
    let src = r#"
class chain;
  rand int hi, m0, m1;
  function int f(int v); return v; endfunction
  constraint k { hi == 10; m1 <= f(hi); m0 <= m1; m0 > 0; }
endclass
class chain_range;
  rand int hi, m0, m1;
  function int f(int v); return v; endfunction
  constraint k { hi inside {[3:6]}; m1 <= f(hi); m0 <= m1; m0 > 0; }
endclass
class side;
  rand int unsigned k; rand int n; rand int m;
  function int f(); return 0; endfunction
  constraint ck  { k <= f(); }
  constraint cnm { n > m; m > 1; n inside {16, 32}; }
endclass
class seq_like;
  int count;
  rand int unsigned seq_kind; rand int n; rand int m;
  function int num_sequences(); return count; endfunction
  constraint pick_sequence {
    (num_sequences() <= 2) || (seq_kind >= 2);
    (seq_kind < num_sequences()) || (seq_kind == 0);
  }
  constraint transfer_rules { n > m; m > 1; n inside {16, 32, 64, 128}; }
endclass
module top;
  chain a; chain_range r; side s; seq_like q;
  int fails, bad;
  initial begin
    a = new(); r = new(); s = new(); q = new();
    repeat (20) begin
      if (!a.randomize()) fails++;
      else if (!(a.hi == 10 && a.m0 > 0 && a.m0 <= a.m1 && a.m1 <= 10)) bad++;
      if (!r.randomize()) fails++;
      else if (!(r.hi >= 3 && r.hi <= 6 && r.m0 > 0 && r.m0 <= r.m1 && r.m1 <= r.hi)) bad++;
      if (!s.randomize()) fails++;
      else if (!(s.k == 0 && s.m > 1 && s.n > s.m && (s.n == 16 || s.n == 32))) bad++;
      if (!q.randomize()) fails++;
      else if (!(q.seq_kind == 0 && q.m > 1 && q.n > q.m)) bad++;
    end
    $display("T|fails=%0d bad=%0d", fails, bad);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate constraint function calls");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(got, ["T|fails=0 bad=0"]);
}
