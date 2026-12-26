//! IEEE 1800-2023 §4.7, §9.4.3: a `wait (cond)` that a write made true
//! resumes in that time step, also when the write is followed by a statement
//! that lets another process run and that process makes the condition false
//! again.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// A mailbox put, a `try_put` and a get that frees a slot.
#[test]
fn mailbox_put_keeps_the_ready_wait() {
    let got = lines(
        r#"
module top;
  mailbox #(int) mb = new, tb = new, full = new(1); logic f = 0, g = 0, h = 0; int n = 0, m = 0, k = 0, z, y, w;
  initial begin wait (f); n++; end
  initial begin wait (g); m++; end
  initial begin wait (h); k++; end
  initial begin mb.get(z); f = 0; end
  initial begin tb.get(y); g = 0; end
  initial begin full.put(1); full.put(2); h = 0; end
  initial begin #30 f = 1; mb.put(1); end
  initial begin #30 g = 1; void'(tb.try_put(1)); end
  initial begin #30 h = 1; full.get(w); end
  initial #40 $display("T|%0d %0d %0d", n, m, k);
endmodule
"#,
    );
    assert_eq!(got, ["1 1 1"]);
}

/// A semaphore key, a named event, the end of a joined process and a `kill`.
#[test]
fn other_releases_keep_the_ready_wait() {
    let got = lines(
        r#"
module top;
  semaphore s = new(0); event e; process p; logic [3:0] f = 0; int n[4] = '{0, 0, 0, 0};
  for (genvar i = 0; i < 4; i++) begin : g initial begin wait (f[i]); n[i]++; end end
  initial begin s.get(); f[0] = 0; end
  initial begin @(e); f[1] = 0; end
  initial begin fork #30 f[2] = 1; join f[2] = 0; end
  initial begin fork begin p = process::self(); #1000; end join_none #1 p.await(); f[3] = 0; end
  initial begin #30 f[0] = 1; s.put(); end
  initial begin #30 f[1] = 1; ->e; end
  initial begin #30 f[3] = 1; p.kill(); end
  initial #40 $display("T|%0d %0d %0d %0d", n[0], n[1], n[2], n[3]);
endmodule
"#,
    );
    assert_eq!(got, ["1 1 1 1"]);
}
