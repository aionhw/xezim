//! IEEE 1800-2023 §7.2, §7.4, §7.10, §11.4.11 (#1845): a read of one member
//! of an unpacked struct must not copy or list the whole struct type, so its
//! cost does not grow with the number of members. An element of an array or
//! queue of structs (`garr[1].m0`, `gq[2].m0`), a method-local struct
//! (`l.m0`) and a struct class property (`p.m0`) each copied the struct type
//! or listed every member leaf on every execution: the element's member
//! signedness lookup copied the element type, the packed-layout probe
//! measured and copied it, the collection-actual probe packed the whole
//! receiver to learn it was no handle, and a property member's leaf was
//! found by listing every leaf.
//!
//! Pins the deterministic `Simulator::type_clone_rows()` counter (struct
//! members copied or listed) across 0 and 80 executions of the conditional
//! member reads over a 64-member struct, and checks every result.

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

big_t g;
big_t garr[4];
big_t gq[$];

class runner;
  big_t p;
  longint sum_e, sum_q, sum_l, sum_p;
  function new();
    p.m0 = 11; p.m1 = 13;
  endfunction
  function void run(int iters);
    big_t l, l2;
    int x;
    l.m0 = 7; l2.m0 = 9;
    for (int i = 0; i < iters; i++) begin
      x = (i[0]) ? garr[1].m0 : garr[2].m0; sum_e += x;
      x = (i[0]) ? gq[2].m0 : gq[3].m0;     sum_q += x;
      x = (i[0]) ? l.m0 : l2.m0;            sum_l += x;
      x = (i[0]) ? p.m0 : p.m1;             sum_p += x;
    end
  endfunction
endclass

module top;
  runner r;
  int bad = 0;
  initial begin
    r = new();
    g.m0 = 1;
    garr[1].m0 = 200; garr[2].m0 = 300;
    gq.push_back(g); gq.push_back(g); gq.push_back(garr[1]); gq.push_back(garr[2]);
    r.run({iters});
    if (r.sum_e !== 250 * {iters}) bad++;
    if (r.sum_q !== 250 * {iters}) bad++;
    if (r.sum_l !== 8 * {iters}) bad++;
    if (r.sum_p !== 12 * {iters}) bad++;
    $display("MEMBER_PROBE sum_e=%0d sum_q=%0d sum_l=%0d sum_p=%0d bad=%0d",
             r.sum_e, r.sum_q, r.sum_l, r.sum_p, bad);
    $finish;
  end
endmodule
"#
    )
}

fn run(iters: usize) -> (String, u64) {
    let sim = xezim::simulate(&design(iters), 100).expect("simulate member probe");
    let line = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .find(|m| m.starts_with("MEMBER_PROBE"))
        .unwrap_or_else(|| panic!("no MEMBER_PROBE line in {:?}", sim.output));
    (line, sim.type_clone_rows())
}

#[test]
fn struct_member_reads_copy_no_struct_types() {
    let (line0, rows0) = run(0);
    let (line80, rows80) = run(80);
    assert_eq!(line0, "MEMBER_PROBE sum_e=0 sum_q=0 sum_l=0 sum_p=0 bad=0");
    assert_eq!(
        line80,
        "MEMBER_PROBE sum_e=20000 sum_q=20000 sum_l=640 sum_p=960 bad=0"
    );
    let delta = rows80.saturating_sub(rows0);
    assert!(
        delta <= 200,
        "struct members copied grew by {delta} ({rows0} for 0 iters -> {rows80} for 80 iters of 4 member reads)"
    );
}
