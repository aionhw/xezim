//! IEEE 1800-2023 §16.10: a match item may assign or increment a local
//! variable, and the value a `local output` formal holds at the end of a
//! match flows out into its actual argument. An increment (`x++`, `++x`,
//! `x--`) counts exactly as the assignment `x = x + 1` does, including in
//! the accumulating-variable idiom that counts repetitions.

use xezim::simulate;

fn run(source: &str) -> Vec<String> {
    let result = simulate(source, 200).unwrap();
    result
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

/// The §16.10 counting idiom: `x` starts at 1 on the rise of `a`, counts
/// the cycles `a` stays high, and flows out when `a` falls.
#[test]
fn increment_match_item_flows_out_of_a_local_output_formal() {
    for (tag, item) in [
        ("post", "x++"),
        ("pre", "++x"),
        ("assign", "x = x + 1"),
        ("compound", "x += 1"),
    ] {
        let source = format!(
            r#"module top;
 logic clk = 0, a = 0; int outv = 0, pc = 0, fc = 0;
 always #5 clk = ~clk;
 sequence s(local output int x);
   ($rose(a), x = 1) ##1 (a, {item})[*0:$] ##1 !a;
 endsequence
 function void capture(int value); outv=value; endfunction
 property p; int count;
   @(posedge clk) $rose(a) |-> s(count) ##0 (1, capture(count));
 endproperty
 a1: assert property (p) pc++; else fc++;
 initial begin
   @(negedge clk); a = 1;
   repeat (3) @(negedge clk); a = 0;
   repeat (3) @(posedge clk); #1;
   $display("T|{tag} pc=%0d fc=%0d outv=%0d", pc, fc, outv);
   $finish;
 end
endmodule"#
        );
        assert_eq!(run(&source), [format!("T|{tag} pc=1 fc=0 outv=3")], "{tag}");
    }
}

/// Sequential increments and a decrement, without a repetition.
#[test]
fn sequential_increment_and_decrement_match_items_flow_out() {
    let source = r#"module top;
 logic clk = 0, a = 0, b = 1; int outv = 0, pc = 0, fc = 0;
 always #5 clk = ~clk;
 sequence s(local output int x);
   (b, x = 5) ##1 (b, x++) ##1 (b, ++x) ##1 (b, x--);
 endsequence
 function void capture(int value); outv=value; endfunction
 property p; int count;
   @(posedge clk) $rose(a) |-> s(count) ##0 (1, capture(count));
 endproperty
 a1: assert property (p) pc++; else fc++;
 initial begin
   @(negedge clk); a = 1;
   repeat (7) @(posedge clk); #1;
   $display("T|seq pc=%0d fc=%0d outv=%0d", pc, fc, outv);
   $finish;
 end
endmodule"#;
    assert_eq!(run(source), ["T|seq pc=1 fc=0 outv=6"]);
}

/// The same count read back through `cover property`.
#[test]
fn increment_match_item_flows_out_of_a_cover() {
    let source = r#"module top;
 logic clk = 0, a = 0; int outv = 0, ncov = 0;
 always #5 clk = ~clk;
 sequence s(local output int x);
   ($rose(a), x = 1) ##1 (a, x++)[*0:$] ##1 !a;
 endsequence
 function void capture(int value); outv=value; endfunction
 property p; int count;
   @(posedge clk) $rose(a) ##0 s(count) ##0 (1, capture(count));
 endproperty
 c1: cover property (p) ncov++;
 initial begin
   @(negedge clk); a = 1;
   repeat (3) @(negedge clk); a = 0;
   repeat (3) @(posedge clk); #1;
   $display("T|cov ncov=%0d outv=%0d", ncov, outv);
   $finish;
 end
endmodule"#;
    assert_eq!(run(source), ["T|cov ncov=1 outv=3"]);
}
