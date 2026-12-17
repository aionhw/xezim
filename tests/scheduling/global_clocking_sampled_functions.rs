//! IEEE 1800-2023 §16.9.4: the global clocking past sampled value functions
//! (`$past_gclk`, `$rose_gclk`, `$fell_gclk`, `$stable_gclk`,
//! `$changed_gclk`) are the sampled value functions clocked by the global
//! clock (§14.14). Each returned 0.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

// Global clock ticks at 5, 15, 25, 35, 45; x is sampled 0, 1, 0, 0, 0.
const SRC: &str = r#"
module t;
  bit clk = 0, x = 0;
  int rs = 0, fl = 0, ch = 0, pa = 0, pr = 0;
  global clocking gck @(posedge clk); endclocking
  always #5 clk = ~clk;
  initial begin #12 x = 1; #10 x = 0; #30 $finish; end
  cover property (@($global_clock) $rose_gclk(x)) rs++;
  cover property (@($global_clock) $fell_gclk(x)) fl++;
  cover property (@($global_clock) $changed_gclk(x)) ch++;
  cover property (@($global_clock) $past_gclk(x)) pa++;
  always @($global_clock) if ($rose_gclk(x)) pr++;
  final $display("R rose=%0d fell=%0d changed=%0d past=%0d proc=%0d", rs, fl, ch, pa, pr);
endmodule
"#;

#[test]
fn past_gclk_functions_sample_on_the_global_clock() {
    assert_eq!(lines(SRC), ["R rose=1 fell=1 changed=2 past=1 proc=1"]);
}
