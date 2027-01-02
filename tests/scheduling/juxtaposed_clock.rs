//! §16.13.3: juxtaposing two clocking events nullifies the first, so
//! `@(posedge d) @(posedge c) x` is equivalent to `@(posedge c) x` and
//! attempts start on `c` alone, whether or not `d` ever ticks.

fn lines(src: &str, prefix: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100).expect("simulate");
    sim.output
        .iter()
        .map(|l| l.message.clone())
        .filter(|l| l.starts_with(prefix))
        .collect()
}

/// `d` never ticks; the three `c` ticks each mature one attempt.
#[test]
fn first_of_two_juxtaposed_clocks_is_nullified() {
    let src = r#"
module t; logic d = 0, c = 0, x = 1; int n = 0, f = 0;
  a1: assert property (@(posedge d) @(posedge c) x) n++; else f++;
  initial begin
    repeat (3) begin #5 c = 1; #5 c = 0; end
    #1 $display("JUX n=%0d f=%0d", n, f);
    $finish;
  end
endmodule
"#;
    assert_eq!(lines(src, "JUX"), ["JUX n=3 f=0"]);
}

/// The nullified clock ticking once does not gate the attempts either,
/// a failing body fails at every tick of the surviving clock, and the
/// parenthesised and named-property forms behave the same.
#[test]
fn juxtaposed_clock_forms_and_failure() {
    let src = r#"
module t; logic d = 0, c = 0, x = 1; int n = 0, f = 0, np = 0, fp = 0;
  property p; @(posedge d) @(posedge c) x; endproperty
  a1: assert property (@(posedge d) @(posedge c) 1'b0) n++; else f++;
  a2: assert property (p) np++; else fp++;
  initial begin
    #2 d = 1;
    repeat (3) begin #5 c = 1; #5 c = 0; end
    #1 $display("JUX2 n=%0d f=%0d np=%0d fp=%0d", n, f, np, fp);
    $finish;
  end
endmodule
"#;
    assert_eq!(lines(src, "JUX2"), ["JUX2 n=0 f=3 np=3 fp=0"]);
}
