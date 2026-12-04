//! IEEE 1800-2023 §7.2, §7.4.5, §11.4.11 (#1765): conditional assignments
//! whose operands are scalar members of an unpacked struct (`x = c ? g.m0 :
//! g.m1;`, `x = c ? garr[1].m0 : garr[2].m0;`, `x = c ? gq[2].m0 : gq[3].m0;`,
//! `x = c ? l.m0 : l2.m0;`) must inspect the declared struct type by borrow
//! rather than cloning the whole struct type on every execution.
//!
//! Pins the deterministic `Simulator::type_clone_rows()` counter across 0 vs
//! 80 executions of four conditional member reads over a 64-member unpacked
//! struct while verifying every computed result.

fn design(iters: usize) -> String {
    let mut members = String::new();
    for i in 0..64 {
        members.push_str(&format!("  int m{i};\n"));
    }
    format!(
        r#"
typedef struct {{
{members}  int tail[2];
}} big_t;

big_t g, w2;
big_t garr[4];
big_t gq[$];

class runner;
  longint sum_a, sum_e, sum_q, sum_l;
  function void run(int iters);
    big_t l, l2;
    int x;
    l.m0 = 7; l2.m0 = 9;
    for (int i = 0; i < iters; i++) begin
      x = (i[0]) ? g.m0 : g.m1;             sum_a += x;
      x = (i[0]) ? garr[1].m0 : garr[2].m0; sum_e += x;
      x = (i[0]) ? gq[2].m0 : gq[3].m0;     sum_q += x;
      x = (i[0]) ? l.m0 : l2.m0;            sum_l += x;
    end
  endfunction
endclass

module top;
  runner r;
  int bad = 0;
  initial begin
    r = new();
    g.m0 = 1; g.m1 = 2;
    w2.m0 = 10; w2.m1 = 20;
    garr[1].m0 = 200; garr[2].m0 = 300;
    gq.push_back(g); gq.push_back(w2); gq.push_back(garr[1]); gq.push_back(garr[2]);
    r.run({iters});
    if (r.sum_a !== 3 * {iters} / 2) bad++;
    if (r.sum_e !== 250 * {iters}) bad++;
    if (r.sum_q !== 250 * {iters}) bad++;
    if (r.sum_l !== 8 * {iters}) bad++;
    $display("STRUCT_PROBE sum_a=%0d sum_e=%0d sum_q=%0d sum_l=%0d bad=%0d",
             r.sum_a, r.sum_e, r.sum_q, r.sum_l, bad);
    $finish;
  end
endmodule
"#
    )
}

fn run(iters: usize) -> (String, u64) {
    let sim = xezim::simulate(&design(iters), 100).expect("simulate struct probe");
    let line = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .find(|m| m.starts_with("STRUCT_PROBE"))
        .unwrap_or_else(|| panic!("no STRUCT_PROBE line in {:?}", sim.output));
    (line, sim.type_clone_rows())
}

#[test]
fn conditional_member_operands_copy_no_struct_types() {
    let (line0, rows0) = run(0);
    let (line80, rows80) = run(80);
    assert_eq!(line0, "STRUCT_PROBE sum_a=0 sum_e=0 sum_q=0 sum_l=0 bad=0");
    assert_eq!(
        line80,
        "STRUCT_PROBE sum_a=120 sum_e=20000 sum_q=20000 sum_l=640 bad=0"
    );
    let delta = rows80.saturating_sub(rows0);
    assert!(
        delta <= 200,
        "struct members copied grew by {delta} ({rows0} for 0 iters -> {rows80} for 80 iters of 4 conditional member reads)"
    );
}
