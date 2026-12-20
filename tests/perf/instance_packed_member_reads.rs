//! IEEE 1800-2023 §7.2.1, §23.10: interpreted code that reads or writes a
//! member of a packed struct in an instance with parameters sized the whole
//! struct type again, and copied it, on every access; with any class object
//! alive the value it selects from was evaluated once more per member level.
//!
//! Pins the deterministic `Simulator::type_clone_rows()` counter (struct
//! members copied or listed) across 2 and 80 rounds of member accesses, and
//! checks that instances which size one member differently stay apart.

fn design(rounds: usize) -> String {
    let pad: String = (0..60).map(|i| format!("logic m{i}; ")).collect();
    format!(
        r#"
module child #(int N = 4);
  struct packed {{
    {pad}
    struct packed {{ logic [N-1:0] a; logic [15-N:0] b; }} [1:0] q;
  }} r;
  class item; endclass
  item h = new;
  int sum;
  initial #1 for (int k = 0; k < {rounds}; k++) begin
    r.q[k[0]].a = '1;
    r.q[k[0]].b = 16'(k);
    sum += r.q[k[0]].a;
    sum += k[1] ? r.q[k[0]].b : 0;
  end
endmodule
module top;
  child #(.N(2)) u0();
  child #(.N(6)) u1();
  for (genvar g = 0; g < 2; g++) begin : c
    child #(.N(2 + 4 * g)) u();
  end
  initial begin
    #2 $display("T|%0d %0d %h %h", u0.sum, u1.sum, u0.r.q, u1.r.q);
    $display("T|%0d %0d %h %h", c[0].u.sum, c[1].u.sum, c[0].u.r.q, c[1].u.r.q);
  end
endmodule
"#
    )
}

/// The line printed for the named instances, and for those in the loop.
fn run(rounds: usize) -> (Vec<String>, u64) {
    let sim = xezim::simulate(&design(rounds), 100).expect("simulate failed");
    let lines = sim.output.iter().map(|o| o.message.clone());
    let lines = lines.filter(|l| l.starts_with("T|")).collect();
    (lines, sim.type_clone_rows())
}

#[test]
fn packed_members_of_an_instance_are_laid_out_once() {
    let (_, rows2) = run(2);
    let (lines80, rows80) = run(80);
    assert_eq!(lines80, ["T|1860 6660 c04fc04e fc4ffc4e"; 2]);
    let delta = rows80.saturating_sub(rows2);
    assert!(
        delta <= 200,
        "struct members copied grew by {delta} ({rows2} for 2 rounds, {rows80} for 80)"
    );
}
