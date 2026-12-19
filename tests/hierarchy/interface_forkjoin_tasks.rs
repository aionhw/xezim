//! IEEE 1800-2023 §25.7.4: every module connected to an interface may define
//! a task the interface declares `extern forkjoin`, and a call through the
//! interface runs all of the definitions concurrently, returning when the
//! last one does. A call to one no connected module defines reports a
//! run-time error and returns with no effect.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R ") || l.contains("forkjoin"))
        .collect()
}

#[test]
fn a_forkjoin_call_runs_every_target_and_waits_for_the_slowest() {
    // Each target answers only for its own address range, after its own
    // delay; the call returns at the slowest target's delay (§25.7.4).
    let out = lines(
        r#"
interface bus;
  int n;
  int data;
  extern forkjoin task count();
  extern forkjoin task rd(input int addr);
  modport tgt(ref n, ref data, export count, rd);
endinterface
module mem #(int lo = 0, int hi = 0, int d = 1) (bus.tgt a);
  task a.count(); a.n++; endtask
  task a.rd(input int addr);
    #d;
    if (addr >= lo && addr <= hi) a.data = addr * 2;
  endtask
endmodule
module top;
  bus b();
  mem #(0, 3, 5) m1(b);
  mem #(4, 7, 10) m2(b);
  mem #(8, 11, 2) m3(b);
  initial begin
    b.n = 0; b.data = -1;
    b.count;
    b.rd(5);
    $display("R n=%0d data=%0d t=%0t", b.n, b.data, $time);
  end
endmodule
"#,
    );
    assert_eq!(out, ["R n=3 data=10 t=10"]);
}

#[test]
fn a_call_with_no_definition_reports_an_error_and_returns() {
    let out = lines(
        r#"
interface bus;
  int n;
  extern forkjoin task ping(input int v);
  modport tgt(ref n, export ping);
endinterface
module quiet(bus.tgt a);
endmodule
module top;
  bus b();
  quiet q(b);
  initial begin
    b.n = 0;
    #3 b.ping(1);
    $display("R after n=%0d t=%0t", b.n, $time);
  end
endmodule
"#,
    );
    assert_eq!(out.len(), 2, "{out:?}");
    assert!(
        out[0].contains("ping") && out[0].contains("forkjoin"),
        "{out:?}"
    );
    assert_eq!(out[1], "R after n=0 t=3");
}
