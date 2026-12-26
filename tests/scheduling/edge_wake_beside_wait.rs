//! §9.4.2, §9.2, §10.3: a block waiting on an event control wakes on every
//! change of a signal it names, including one made later in the same time
//! step by a continuous update from another block's write. A level-sensitive
//! `wait` process anywhere in the design must not change that: checking its
//! condition settled the continuous assignments, which consumed the pending
//! update without the edge detect that follows a settle, so the next stage
//! of a chain never woke. The expected lines are the reference simulator's.

use xezim::simulate;

fn shown(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

const WAITER: &str = "  int unsigned req, seen;
  always begin
    wait (req != seen);
    seen = req;
  end
";

const OR: &str = "@(in_val or in_sl)";
const SINGLE: &str = "@(in_val)";
const EDGES: &str = "@(posedge in_val[3] or negedge in_val[3] or posedge in_sl)";

/// `stages` inverting stages in a chain, each `out = (in > 4) ? 0 : 9`, at
/// rest from time 0. At t=1 and t=2 the testbench changes the chain input
/// and the shared `s` together: every stage sensitive to `s` runs once on
/// the old input, then again when its input settles.
fn chain(control: &str, waiter: bool, stages: usize) -> String {
    let waiter = if waiter { WAITER } else { "" };
    let mut insts = String::new();
    for k in 0..stages {
        let init = if k % 2 == 0 { 9 } else { 0 };
        insts.push_str(&format!(
            "  stage #({init}) u{k}(.in_val(n[{k}]), .out_val(n[{}]), .in_sl(s));\n",
            k + 1
        ));
    }
    let fmt: Vec<String> = (1..=stages).map(|k| format!("n{k}=%0d")).collect();
    let args: Vec<String> = (1..=stages).map(|k| format!("n[{k}]")).collect();
    let (fmt, args) = (fmt.join(" "), args.join(", "));
    format!(
        r#"
module stage #(parameter logic [3:0] INIT = 0)
  (input logic [3:0] in_val, output logic [3:0] out_val = INIT, input logic in_sl);
{waiter}  always {control} begin
    out_val = (in_val > 4) ? 4'd0 : 4'd9;
  end
endmodule
module top;
  logic [3:0] a = 0;
  logic s = 0;
  wire [3:0] n[0:{stages}];
  assign n[0] = a;
{insts}  initial begin
    #1 $display("T|t1 {fmt}", {args});
    a = 9; s = 1;
    #1 $display("T|t2 {fmt}", {args});
    a = 2; s = 0;
    #1 $display("T|t3 {fmt}", {args});
    $finish;
  end
endmodule
"#
    )
}

const FOUR: [&str; 3] = [
    "T|t1 n1=9 n2=0 n3=9 n4=0",
    "T|t2 n1=0 n2=9 n3=0 n4=9",
    "T|t3 n1=9 n2=0 n3=9 n4=0",
];

const ONE: [&str; 3] = ["T|t1 n1=9", "T|t2 n1=0", "T|t3 n1=9"];

#[test]
fn or_control_beside_wait_sees_second_change() {
    assert_eq!(shown(&chain(OR, true, 4)), FOUR);
}

#[test]
fn edge_control_beside_wait_sees_second_change() {
    assert_eq!(shown(&chain(EDGES, true, 4)), FOUR);
}

#[test]
fn single_control_beside_wait_sees_second_change() {
    assert_eq!(shown(&chain(SINGLE, true, 4)), FOUR);
}

#[test]
fn controls_without_wait_see_second_change() {
    for control in [OR, SINGLE, EDGES] {
        assert_eq!(shown(&chain(control, false, 4)), FOUR, "{control}");
    }
}

#[test]
fn one_stage_beside_wait() {
    for (control, waiter) in [(OR, true), (SINGLE, true), (EDGES, true), (OR, false)] {
        assert_eq!(shown(&chain(control, waiter, 1)), ONE, "{control} {waiter}");
    }
}

/// One instance whose input changes twice in a time step: the testbench
/// answers the stage's first output by writing its input again.
#[test]
fn one_instance_answered_in_the_same_step() {
    for (control, waiter) in [(OR, true), (SINGLE, true), (EDGES, true), (OR, false)] {
        let waiter = if waiter { WAITER } else { "" };
        let src = format!(
            r#"
module stage(input logic [3:0] in_val, output logic [3:0] out_val, input logic in_sl);
{waiter}  always {control} begin
    out_val = (in_val > 4) ? 4'd0 : 4'd9;
  end
endmodule
module top;
  logic [3:0] a = 0;
  logic s = 0;
  wire [3:0] y;
  stage u0(.in_val(a), .out_val(y), .in_sl(s));
  always @(y) if (y == 0) a = 2;
  initial begin
    #1 a = 9;
    #1 $display("T|final a=%0d y=%0d", a, y);
    $finish;
  end
endmodule
"#
        );
        assert_eq!(shown(&src), ["T|final a=2 y=9"], "{control}");
    }
}
