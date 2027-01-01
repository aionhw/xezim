//! §7.2, §7.6, §13.4.1: a whole queue or dynamic array of plain values that a
//! struct carries into, out of or through a function is copied as one run.
//! The `coll_elem_copies` profile counter counts the elements such copies
//! still move one at a time by name; the ceiling keeps the cost of a call
//! from growing with one name per element again. The second design checks
//! what a copy does to each element type, to a shorter and longer target,
//! and to the readers of the target.
use std::process::Command;

const CARRIED: &str = r#"
module top;
  typedef struct { int tag; byte unsigned d[]; int q[$]; } carrier_t;
  function automatic carrier_t make(int tag, byte unsigned d[], int q[$]);
    carrier_t c;
    c.tag = tag; c.d = d; c.q = q;
    return c;
  endfunction
  function automatic carrier_t pass(carrier_t x);
    byte unsigned d[];
    d = x.d;
    return make(x.tag + 1, d, x.q);
  endfunction
  carrier_t a, b;
  int errors = 0;
  initial begin
    a.d = new[500];
    foreach (a.d[i]) a.d[i] = i % 251;
    for (int i = 0; i < 300; i++) a.q.push_back(-i);
    for (int k = 0; k < 20; k++) begin
      a.d[7] = k;
      b = pass(a);
      if (b.d.size() != 500 || b.q.size() != 300 || b.tag != 1) errors++;
      if (b.d[7] != k || b.d[499] != 499 % 251 || b.q[299] != -299) errors++;
    end
    $display("T|errors=%0d", errors);
    $finish;
  end
endmodule
"#;

const VALUES: &str = r#"
module top;
  typedef struct { byte s[]; logic [3:0] l[]; bit [3:0] b[]; real r[]; } mix_t;
  mix_t a, b;
  function automatic mix_t id(mix_t x); mix_t y; y = x; return y; endfunction
  int g[], h[], sum, wakes = 0;
  always_comb begin
    sum = 0;
    foreach (h[i]) sum += h[i];
  end
  always @(sum) wakes++;
  int q1[$], q2[$], bounded[$:2];
  initial begin
    a.s = '{-1, 5, -128};
    a.l = '{4'hx, 4'b1z01, 4'h7};
    a.b = '{4'hf, 4'h1};
    a.r = '{0.5, -2.25};
    b = id(a);
    $display("T|s=%0d,%0d,%0d", b.s[0], b.s[1], b.s[2]);
    $display("T|l=%b,%b,%b", b.l[0], b.l[1], b.l[2]);
    $display("T|b=%b,%b r=%0.2f,%0.2f", b.b[0], b.b[1], b.r[0], b.r[1]);
    // The copy is a copy.
    a.s[0] = 9; b.s[1] = 77;
    $display("T|own=%0d,%0d", b.s[0], a.s[1]);
    // Longer over shorter, shorter over longer, empty over full.
    a.s = '{1, 2, 3, 4, 5}; b = id(a);
    $display("T|grow=%0d,%0d", b.s.size(), b.s[4]);
    a.s = '{8}; b = id(a);
    $display("T|shrink=%0d,%0d,%0d", b.s.size(), b.s[0], b.s[1]);
    a.s = new[0]; b = id(a);
    $display("T|empty=%0d,%0d", b.s.size(), b.s[0]);
    // A reader of the target runs again, for the same size too.
    g = '{1, 2, 3}; h = g; #1;
    $display("T|sum=%0d", sum);
    g[1] = 20; h = g; #1;
    $display("T|sum=%0d wakes=%0d", sum, wakes);
    // A queue that lost its front starts past index 0.
    q1 = '{10, 11, 12, 13, 14};
    void'(q1.pop_front()); void'(q1.pop_front());
    q2 = '{1}; q2.push_front(0); q2 = q1;
    $display("T|q=%p", q2);
    q2.push_back(99); void'(q2.pop_front());
    $display("T|q=%p %p", q2, q1);
    $finish;
  end
endmodule
"#;

fn run(design: &str) -> (Vec<String>, u64) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_collection_copies_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), design).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", "--no-cache"])
        .arg(dir.join("design.sv"))
        .env("XEZIM_PROFILE_TIMING", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    let lines = text
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_string)
        .collect();
    let copies = text
        .lines()
        .find_map(|l| l.split("coll_elem_copies=").nth(1))
        .and_then(|n| n.trim().parse().ok())
        .expect("coll_elem_copies counter");
    (lines, copies)
}

#[test]
fn a_struct_carries_a_collection_as_one_run() {
    let (lines, copies) = run(CARRIED);
    assert_eq!(lines, ["T|errors=0"]);
    // 20 calls that each pass 800 elements through several copies.
    assert!(copies < 2_000, "{copies} elements copied by name");
}

#[test]
fn a_whole_copy_keeps_element_types_sizes_and_readers() {
    let (lines, _) = run(VALUES);
    assert_eq!(
        lines,
        [
            "T|s=-1,5,-128",
            "T|l=xxxx,1z01,0111",
            "T|b=1111,0001 r=0.50,-2.25",
            "T|own=-1,5",
            "T|grow=5,5",
            "T|shrink=1,8,0",
            "T|empty=0,0",
            "T|sum=6",
            "T|sum=24 wakes=2",
            "T|q='{12, 13, 14}",
            "T|q='{13, 14, 99} '{12, 13, 14}",
        ]
    );
}
