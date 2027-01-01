//! §16.9.3: how often the operand of a sampled-value function is evaluated. A
//! `$past` whose gate is closed or whose own clock did not tick takes no
//! sample at a tick of the assertion, and neither do the other functions with
//! a clock of their own. The interpreter then evaluates the operand for its
//! current value, but only where it gets to the call
//! (`en || $past(f(), 1, g)`). An operand like `8'(f())` it also evaluates at
//! the other ticks, to find its width. A compiled boolean reads every
//! sampled-value function before it runs and evaluates no operand, so one
//! with an operand that can have an effect stays with the interpreter: the
//! calls of `f` are the same in every mode.
//!
//! Two more things depend on these evaluations. A sampled-value function in a
//! `with` clause or in the body of a function that the operand calls has its
//! history from the first one on, and a property read through a null handle
//! ends the simulation.
//!
//! The other booleans compile. At a tick where one needs a current value that
//! is not on file, the interpreter evaluates it (`no_sample`).
use super::sampled_operand_code::{
    MODES, assert_no_divergence, counter_of, design_dir, refused_of, run_in, t_lines, try_run_in,
};

/// Every mode by itself, with every evaluation checked and with nothing
/// compiled, and whether it compiles.
fn modes() -> impl Iterator<Item = (Vec<(&'static str, &'static str)>, bool)> {
    let more = [
        None,
        Some(("XEZIM_PURE_VERIFY", "1")),
        Some(("XEZIM_PURE_EXPRS", "0")),
    ];
    MODES.iter().flat_map(move |env| {
        more.into_iter().map(|m| {
            let compiles = m != Some(("XEZIM_PURE_EXPRS", "0"));
            (env.iter().copied().chain(m).collect(), compiles)
        })
    })
}

/// Calls of the function in the operand of a `$past` that `en` keeps the
/// interpreter from: with its gate closed, open, open at every third tick and
/// open late, and with none; and in a `$rose`.
const CALLS: &str = "`timescale 1ps/1ps
module top;
  logic clk = 0;
  initial forever #5 clk = ~clk;
  logic en = 1, on = 1, g = 0, late = 0;
  int cyc = 0, n [6];
  function automatic bit f(int k); n[k]++; return 1; endfunction
  always @(negedge clk) begin
    cyc <= cyc + 1; g <= cyc % 3 == 1; late <= cyc >= 11;
  end
  a0: assert property (@(posedge clk) en || $past(f(0), 1, 1'b0));
  a1: assert property (@(posedge clk) en || $past(f(1), 1, on));
  a2: assert property (@(posedge clk) en || $past(f(2), 1, g));
  a3: assert property (@(posedge clk) en || $past(f(3), 2, late));
  a4: assert property (@(posedge clk) en || $past(f(4)));
  a5: assert property (@(posedge clk) en || $rose(f(5)));
  initial #203 begin
    foreach (n[i]) $display(\"T %0d calls %0d\", i, n[i]);
    $finish;
  end
endmodule
";

/// Two calls for the default value as the assertion is registered, and one
/// for each sample taken.
const CALLS_EXPECTED: [&str; 6] = [
    "T 0 calls 2",
    "T 1 calls 22",
    "T 2 calls 8",
    "T 3 calls 10",
    "T 4 calls 22",
    "T 5 calls 22",
];

/// One assertion of the boolean `BOOLEAN`, with the calls of the functions in
/// it counted. `slow` has three edges.
const ONE: &str = "`timescale 1ps/1ps
interface bus(input logic clk);
  typedef struct packed { logic [3:0] h, l; } pair_t;
  pair_t p = 3; logic [7:0] d = 3;
  function automatic bit fn(); top.n++; return 1; endfunction
endinterface
module top;
  logic clk = 0, slow = 0, x = 0, en = 1;
  initial forever #5 clk = ~clk;
  int cyc = 0, n = 0, i = 1;
  function automatic bit f(bit v); n++; return v; endfunction
  typedef struct packed { logic [3:0] h, l; } pair_t;
  typedef struct { pair_t p; int b; } row_t;
  row_t r [2] = '{'{8'h33, 4}, '{8'h45, 6}};
  class c;
    int d = 3; static pair_t p = 3;
    static function bit m(); top.n++; return 1; endfunction
    function bit k(); top.n++; return 1; endfunction
  endclass
  c o = new;
  bus b(clk), b2(clk); virtual bus v = b; virtual bus va [2] = '{b, b2};
  always @(negedge clk) begin
    cyc <= cyc + 1; x <= ~x;
    if (cyc % 4 == 2) slow <= ~slow;
  end
  sequence s; @(posedge clk) x ##1 !x; endsequence
  a0: assert property (@(posedge clk) BOOLEAN);
  initial #203 begin $display(\"T calls %0d\", n); $finish; end
endmodule
";

/// Functions whose operand calls one that counts, and its calls when the
/// interpreter gets to the operand at none of the 20 ticks and at each: with
/// a clock of its own or a closed gate there is no sample, and `triggered`
/// counts by its value after the sampler ran (§16.13.6), so it is sampled
/// twice a tick. `c::m`, `o.k`, `b.fn` and `v.fn` are calls without
/// parentheses (§13.5.5).
const REACHED: [(&str, u64, u64); 21] = [
    ("$rose(f(1), @(posedge slow))", 5, 25),
    ("$fell(f(1), @(posedge slow))", 5, 25),
    ("$stable(f(1), @(posedge slow))", 5, 25),
    ("$changed(f(1), @(posedge slow))", 5, 25),
    ("$rose(f(s.triggered))", 42, 62),
    ("$past(f(1), 0, , @(posedge slow))", 5, 25),
    ("$past(f(1), 0, 1'b0)", 2, 22),
    ("$past(f(s.triggered), 0)", 42, 62),
    ("$past(f(1), 1, , @(posedge slow))", 5, 25),
    ("$past(f(1), 1, 1'b0)", 2, 22),
    ("$past(f(1), 2, x)", 12, 22),
    ("$past(f(s.triggered), 1)", 42, 62),
    ("$past($past(f(1), 1, 1'b0), 1, x)", 14, 24),
    ("$past(r[f(1)].p.h, 1, 1'b0)", 2, 22),
    ("$past(n++, 1, 1'b0)", 1, 21),
    ("$past(c::m, 1, 1'b0)", 2, 22),
    ("$past(o.k, 1, 1'b0)", 2, 22),
    ("$past(b.fn, 1, 1'b0)", 2, 22),
    ("$past(v.fn, 1, 1'b0)", 2, 22),
    // Building a program for these evaluated the operand once more.
    ("$past(c::m(), 1, 1'b0)", 2, 22),
    ("$past(8'(f(1)), 1, 1'b0)", 2, 22),
];

/// The functions in `boolean` run `calls` times in every mode. With programs,
/// the interpreter evaluates the boolean at 20 ticks for the reason `left`,
/// or at none.
fn assert_calls(tag: &str, boolean: &str, calls: u64, left: Option<&str>) {
    assert_calls_in(ONE, tag, boolean, calls, left);
}

/// `assert_calls` with the assertion of `design`.
fn assert_calls_in(design: &str, tag: &str, boolean: &str, calls: u64, left: Option<&str>) {
    let dir = design_dir(tag, &design.replace("BOOLEAN", boolean));
    for (env, compiles) in modes() {
        let text = run_in(&dir, &env, &[]);
        let what = format!("{boolean} {env:?}:\n{text}");
        assert_eq!(t_lines(&text), [format!("T calls {calls}")], "{what}");
        assert_no_divergence(&text, &what);
        if compiles {
            let evals = refused_of(&text, "sva_leaf");
            let evals: Vec<_> = evals.iter().map(|r| (r.0.as_str(), r.2)).collect();
            assert_eq!(evals, Vec::from_iter(left.map(|why| (why, 20))), "{what}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The interpreter gets to the operand at every tick or at none, and
/// evaluates it for its current value there.
#[test]
fn an_operand_with_an_effect_is_evaluated_where_the_interpreter_does() {
    let left = Some("sampled_value");
    for (call, skipped, reached) in REACHED {
        assert_calls("gate_skipped", &format!("en || {call}"), skipped, left);
        assert_calls("gate_reached", &format!("!en || {call}"), reached, left);
    }
}

/// The addition evaluates the operand for its width too, at every tick with
/// or without a sample.
#[test]
fn an_operand_evaluated_for_its_width_stays_with_the_interpreter() {
    for more in ["", ", 1, 1'b0", ", 1, x"] {
        let boolean = format!("$past(8'(f(1)){more}) + 8'd1 > 8'd3");
        assert_calls("gate_width", &boolean, 42, Some("sampled_value"));
    }
}

/// The sampler evaluates the gate, and for it the operand in the gate, which
/// has no sample.
#[test]
fn a_gate_has_its_operand_evaluated() {
    for en in ["en", "!en"] {
        let boolean = format!("{en} || $past(x, 1, $past(f(1), 1, 1'b0))");
        assert_calls("gate_in_gate", &boolean, 22, None);
    }
}

/// Evaluating these operands shows nowhere, so their booleans compile: they
/// read variables, also through a select that does not fold, behind a virtual
/// interface (§25.9) and in a class (§8.9). The interpreter evaluates those
/// that need a current value that is not on file.
#[test]
fn an_operand_without_an_effect_compiles() {
    for name in [
        "!x",
        "s.triggered",
        "r[i].p.h",
        "v.d",
        "v.p.h",
        "v.clk",
        "va[1].d",
        "va[i].p.l",
        "c::p.h",
        "$root.top.b.d",
        "v == null",
        "$countones({x, x})",
    ] {
        let boolean = format!("!en || $past({name}, 1, 1'b0)");
        assert_calls("gate_plain", &boolean, 0, None);
    }
    for call in [
        "$rose(!x, @(posedge slow))",
        "$fell(!x, @(posedge slow))",
        "$stable(!x, @(posedge slow))",
        "$changed(!x, @(posedge slow))",
        "$rose(!s.triggered)",
        "$past(!x, 0, , @(posedge slow))",
        "$past(!x, 0, 1'b0)",
        "$past(s.triggered, 0)",
    ] {
        let boolean = format!("!en || {call}");
        assert_calls("gate_live", &boolean, 0, Some("no_sample"));
    }
}

/// One assertion in a module with an interface port.
const PORT: &str = "`timescale 1ps/1ps
interface bus(input logic clk);
  typedef struct packed { logic [3:0] h, l; } pair_t;
  pair_t p = 8'h35; logic [7:0] d = 3;
  function automatic bit fn(); top.n++; return 1; endfunction
endinterface
module sub(input logic clk, bus b);
  a0: assert property (@(posedge clk) BOOLEAN);
endmodule
module top;
  logic clk = 0;
  initial forever #5 clk = ~clk;
  int n = 0;
  bus b(clk);
  sub u(clk, b);
  initial #203 begin $display(\"T calls %0d\", n); $finish; end
endmodule
";

/// A select and a structure's member of an interface port's variable (§25.3)
/// are data, and the interface's function is a call.
#[test]
fn an_operand_read_through_an_interface_port_compiles() {
    for name in ["b.d[1]", "b.p.h"] {
        let boolean = format!("$past({name}, 1, 1'b0) == 1");
        assert_calls_in(PORT, "gate_port", &boolean, 0, None);
    }
    let left = Some("sampled_value");
    assert_calls_in(PORT, "gate_port_call", "$past(b.fn, 1, 1'b0)", 22, left);
}

/// A function of an instance, with a variable of its name in the top module.
/// It returns another value from the eighth tick on.
const HIDDEN: &str = "`timescale 1ps/1ps
module sub(input logic clk);
  int calls = 0, k = 0, fails = 0;
  function automatic logic [3:0] f; calls++; return 4'(k / 8); endfunction
  always @(posedge clk) k <= k + 1;
  a0: assert property (@(posedge clk) BOOLEAN) else fails++;
  final $display(\"T calls %0d fails %0d\", calls, fails);
endmodule
module top;
  logic clk = 0;
  logic [3:0] f = 0;
  always #5 clk = ~clk;
  sub u(clk);
  initial #900 $finish;
endmodule
";

/// `f` is the function of the instance and not the outer variable (§23.9), so
/// the interpreter evaluates the operand, once for each sample at 90 ticks.
#[test]
fn a_function_with_the_name_of_an_outer_variable_is_called() {
    for (boolean, fails) in [("$past(f) == 4'h0", 81), ("$stable(f) || k < 0", 11)] {
        let dir = design_dir("gate_hidden", &HIDDEN.replace("BOOLEAN", boolean));
        for (env, compiles) in modes() {
            let text = run_in(&dir, &env, &[]);
            let what = format!("{boolean} {env:?}:\n{text}");
            let want = format!("T calls 90 fails {fails}");
            assert_eq!(t_lines(&text), [want], "{what}");
            assert_no_divergence(&text, &what);
            if compiles {
                let left = [("other_name".to_string(), 1, 90)];
                assert_eq!(refused_of(&text, "sampled_operand"), left, "{what}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A null handle's property ends the simulation where the interpreter gets to
/// it, at a tick with no sample too.
#[test]
fn a_property_of_a_null_handle_ends_the_simulation() {
    let design = ONE
        .replace("BOOLEAN", "!en || $past(o.d, 1, cyc < 5)")
        .replace("c o = new;", "c o = new; initial #142 o = null;");
    let dir = design_dir("gate_null", &design);
    for (env, _) in modes() {
        let (ok, text) = try_run_in(&dir, &env, &[]);
        assert!(!ok, "{env:?}:\n{text}");
        let fault = "null object dereference: 'o.d' read through a null handle (t=145)";
        assert!(text.contains(fault), "{env:?}:\n{text}");
        assert!(t_lines(&text).is_empty(), "{env:?}:\n{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The operand of `$past` is evaluated where its watch takes a sample, and at
/// no other tick, in every mode.
#[test]
fn a_closed_gate_leaves_the_operand_alone() {
    let dir = design_dir("gate_calls", CALLS);
    for (env, compiles) in modes() {
        let text = run_in(&dir, &env, &[]);
        assert_eq!(t_lines(&text), CALLS_EXPECTED, "{env:?}:\n{text}");
        assert_no_divergence(&text, &format!("{env:?}"));
        if compiles {
            let want = [("sampled_value".to_string(), 6, 120)];
            assert_eq!(refused_of(&text, "sva_leaf"), want, "{env:?}:\n{text}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Gated `$past` against histories kept in registers: with samples from the
/// first tick on (`p0`), with none at any tick (`p1`), with some at every
/// third tick (`p2`), and with none until the gate opens late (`p3` to `p7`:
/// one and two ticks back, of a function, signed, and of another gated
/// `$past`). `p8` goes back no tick and reads the operand's current value;
/// `p9` has a clock of its own. In `p10` and `p11` the operand calls a
/// function that reads `$past`, or has a `with` clause that does. They get to
/// it from `sel` on, or once `q` has an element, and that history is as old
/// when the gate opens because the interpreter evaluates the operand before.
const VALUES: &str = "`timescale 1ps/1ps
module top;
  logic clk = 0, slow = 0;
  initial forever #5 clk = ~clk;
  default clocking cb @(posedge clk); endclocking
  logic on = 1, off = 0, g = 0, late = 0, sel = 0;
  logic [7:0] a = 8'h35, b = 8'h0b;
  logic signed [7:0] s = -8'sd9;
  int q [$];
  int cyc = 0, pc [16], fc [16];
  always @(negedge clk) begin
    cyc <= cyc + 1; a <= a * 5 + 1; b <= {b[6:0], b[7] ^ b[3]}; s <= s * 3 + 8'sd1;
    g <= cyc % 3 == 1; late <= cyc >= 11; sel <= cyc >= 5;
    if (cyc % 4 == 2) slow <= ~slow;
    if (cyc == 5) q.push_back(1);
  end
  function automatic logic [7:0] sum(); return a ^ b; endfunction
  function automatic logic [7:0] was(); if (sel) return $past(a, 3); return 8'h55; endfunction
  // The histories in registers, from each operand's first value.
  logic [7:0] on1 = 8'h35 + 8'h0b, g1 = 8'h35 + 8'h0b, late1 = 8'h35 + 8'h0b, late2 = 8'h35 + 8'h0b;
  logic [7:0] f1 = 8'h35 ^ 8'h0b, w1 = 8'h55, a1 = 8'h35, a2 = 8'h35, a3 = 8'h35, n1 = 8'h35, in1 = 8'h35, c1 = 8'h35;
  logic signed [7:0] s1 = -8'sd9;
  int q1 = 0;
  always @(posedge clk) begin
    a1 <= a; a2 <= a1; a3 <= a2; on1 <= a + b;
    if (g) begin g1 <= a + b; in1 <= a; end
    if (late) begin
      late1 <= a + b; late2 <= late1; f1 <= a ^ b; s1 <= s; n1 <= in1;
      w1 <= sel ? a3 : 8'h55; q1 <= q.size() != 0 ? a1 : 0;
    end
  end
  // `slow` rises as `a` changes: `a1` is `a` before that time step.
  always @(posedge slow) c1 <= a1;
  p0: assert property (@(posedge clk) $past(8'(a + b), 1, on) === on1) pc[0]++; else fc[0]++;
  p1: assert property (@(posedge clk) $past(8'(a + b), 1, off) === 8'h40) pc[1]++; else fc[1]++;
  p2: assert property (@(posedge clk) $past(8'(a + b), 1, g) === g1) pc[2]++; else fc[2]++;
  p3: assert property (@(posedge clk) $past(8'(a + b), 1, late) === late1) pc[3]++; else fc[3]++;
  p4: assert property (@(posedge clk) $past(8'(a + b), 2, late) === late2) pc[4]++; else fc[4]++;
  p5: assert property (@(posedge clk) $past(sum(), 1, late) === f1) pc[5]++; else fc[5]++;
  p6: assert property (@(posedge clk) $past(s, 1, late) + 16'sd0 === 16'(s1)) pc[6]++; else fc[6]++;
  p7: assert property (@(posedge clk) $past($past(a, 1, g), 1, late) === n1) pc[7]++; else fc[7]++;
  p8: assert property (@(posedge clk) $past(8'(a + b), 0, g) === 8'(a + b)) pc[8]++; else fc[8]++;
  p9: assert property (@(posedge clk) $past(a, 1, , @(posedge slow)) === c1) pc[9]++; else fc[9]++;
  p10: assert property (@(posedge clk) $past(was(), 1, late) === w1) pc[10]++; else fc[10]++;
  p11: assert property (@(posedge clk) $past(int'(q.sum() with (int'($past(a)))), 1, late) === q1) pc[11]++; else fc[11]++;
  initial #203 begin
    for (int i = 0; i < 12; i++) $display(\"T %0d pass %0d fail %0d\", i, pc[i], fc[i]);
    $finish;
  end
endmodule
";

/// The lines of `VALUES` when every row holds at each of its 20 ticks.
fn every_row_holds() -> Vec<String> {
    let mut rows: Vec<String> = (0..12).map(|k| format!("T {k} pass 20 fail 0")).collect();
    rows.sort_unstable();
    rows
}

/// The booleans of `p5`, `p10` and `p11` stay with the interpreter, as their
/// operands have calls. The other nine compile, and `p8`, which needs the
/// current value, goes to the interpreter at the 14 ticks where its gate is
/// closed.
fn assert_left_to_the_interpreter(text: &str) {
    assert_eq!(counter_of(text, "sva_leaf", "compiled="), 9, "{text}");
    let left = refused_of(text, "sva_leaf");
    let want = [("no_sample", 0, 14), ("sampled_value", 3, 60)];
    let want = want.map(|(why, n, evals)| (why.to_string(), n, evals));
    assert_eq!(left, want, "{text}");
}

/// Every `$past` has the value its registers hold, compiled, checked against
/// the interpreter at every evaluation, and interpreted.
#[test]
fn a_gated_past_reads_its_history() {
    let dir = design_dir("gate_values", VALUES);
    for (env, compiles) in modes() {
        let text = run_in(&dir, &env, &[]);
        assert_eq!(t_lines(&text), every_row_holds(), "{env:?}:\n{text}");
        assert_no_divergence(&text, &format!("{env:?}"));
        if compiles {
            assert_left_to_the_interpreter(&text);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same where the function of `p10` is a class method (§8.10).
#[test]
fn a_method_that_reads_past_stays_with_the_interpreter() {
    let design = VALUES
        .replace("$past(was()", "$past(k::was()")
        .replace(
            "function automatic logic [7:0] was()",
            "class k; static function logic [7:0] was()",
        )
        .replace(
            "return 8'h55; endfunction",
            "return 8'h55; endfunction endclass",
        );
    assert_eq!(design.matches("k::was()").count(), 1);
    let dir = design_dir("gate_method", &design);
    let text = run_in(&dir, &[], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&text), every_row_holds(), "{text}");
    assert_left_to_the_interpreter(&text);
}
