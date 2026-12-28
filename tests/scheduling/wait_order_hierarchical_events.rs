//! IEEE 1800-2023 §15.5.4: `wait_order` takes hierarchical event names, in
//! the top module and in an instance, and follows the order of the triggers.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// In an instance, in an interface and by a hierarchical name; both outcomes.
#[test]
fn events_of_an_instance() {
    let got = lines(
        r#"
interface eif; event p, q; endinterface
module s #(int D = 1);
  event a, b; int n = 0;
  initial begin #1; wait_order (a, b) n = 1; else n = 2; end
  if (D) initial begin #2 ->a; #1 ->b; end
  else initial begin #2 ->b; #1 ->a; end
endmodule
module top;
  s #(1) u(); s #(0) v(); eif i(); int n = 0, m = 0;
  initial begin #1; wait_order (i.p, i.q) n = 1; else n = 2; end
  initial begin #1; wait_order (u.a, v.a, i.q) m = 1; else m = 2; end
  initial begin #3 ->i.p; #2 ->i.q; #1 $display("T|%0d %0d %0d %0d", u.n, v.n, n, m); end
endmodule
"#,
    );
    assert_eq!(got, ["1 2 1 1"]);
}

/// Two triggers of one time step count in the order in which they ran.
#[test]
fn events_in_one_time_step() {
    let got = lines(
        r#"
module top;
  event a, b, c; int n = 0, m = 0;
  initial begin wait_order (a, b, c) n = 1; else n = 2; end
  initial begin #10; wait_order (a, b, c) m = 1; else m = 2; end
  initial begin
    #1 ->a; ->b; ->c;
    #14 ->a; ->c; ->b;
    #1 $display("T|%0d %0d", n, m);
  end
endmodule
"#,
    );
    assert_eq!(got, ["1 2"]);
}
