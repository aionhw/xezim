//! §11.5.1, §6.3.1: a bit, part or member store into a formal, local or
//! result of an inlined function writes its own bits and leaves the others as
//! they are, z included. The store merged with a mask,
//! `(y & keep) | (v << lo)`, in which `z & 1` and `z | 0` are x. The values
//! match Icarus Verilog 13.0.

fn lines(name: &str, src: &str) -> (Vec<String>, String) {
    let dir = std::env::temp_dir().join(format!("xezim_local_z_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write temporary design");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&path)
        .output()
        .expect("run design");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout);
    let got = text.lines().filter(|l| l.starts_with("T ")).map(String::from).collect();
    (got, format!("{text}{}", String::from_utf8_lossy(&out.stderr)))
}

/// Constant and run-time indices, signed and unsigned bases, a 40-bit local
/// and members of a packed structure.
#[test]
fn stores_into_formals_and_locals_keep_the_other_bits() {
    let (got, text) = lines(
        "keep",
        r#"
module top;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } pr_t;
  logic [7:0] v; logic [3:0] k; int s; logic d; logic [1:0] d2;
  logic [7:0] p1, p2, p3, p4, p5; logic [39:0] q6, q7, w;
  pr_t ps; logic [3:0] n; pr_t r1, r2;
  function automatic logic [7:0] h1(logic [7:0] x, logic [3:0] k, logic d); logic [7:0] y; y = x; y[k] = d; return y; endfunction
  function automatic logic [0:7] h2(logic [0:7] x, logic [3:0] k, logic d); logic [0:7] y; y = x; y[k] = d; return y; endfunction
  function automatic logic [7:0] h3(logic [7:0] x, logic [1:0] d); h3 = x; h3[4] = d[0]; h3[2:1] = d; endfunction
  function automatic logic [7:0] h4(logic [7:0] x, logic [3:0] k, logic [1:0] d); h4 = x; h4[k +: 2] = d; endfunction
  function automatic logic [7:0] h5(logic [7:0] x, int s, logic [1:0] d); h5 = x; h5[s +: 2] = d; endfunction
  function automatic logic [39:0] h6(logic [39:0] x, logic [5:0] k, logic d); h6 = x; h6[k] = d; endfunction
  function automatic logic [39:0] h7(logic [39:0] x, int s, logic [1:0] d); h7 = x; h7[s +: 2] = d; endfunction
  function automatic pr_t f1(pr_t x, logic [3:0] n); pr_t y; y = x; y.b = n; return y; endfunction
  function automatic pr_t f2(pr_t x, logic [3:0] n); f2 = x; f2.a = n; endfunction
  always_comb begin p1 = h1(v, k, d); p2 = h2(v, 4'd7 - k, d); p3 = h3(v, d2); end
  always_comb begin p4 = h4(v, k, d2); p5 = h5(v, s, d2); q6 = h6(w, {2'b0, k}, d); q7 = h7(w, s, d2); end
  always_comb begin r1 = f1(ps, n); r2 = f2(ps, n); end
  initial begin
    v = 8'bx0z00011; w = {32'h0, 8'bx0z00011}; k = 0; s = -1; d = 1'bx; d2 = 2'bz1;
    ps = 8'bz01x_0z10; n = 4'b1z0x; #1;
    $display("T %b %b %b %b %b %b %b", p1, p2, p3, p4, p5, q6[7:0], q7[7:0]);
    $display("T %b %b", r1, r2);
    k = 1; s = 6; d = 1'bz; d2 = 2'b0z; #1;
    $display("T %b %b %b %b %b %b %b", p1, p2, p3, p4, p5, q6[7:0], q7[7:0]);
    k = 4'd9; s = 8; d = 1; #1;
    $display("T %b %b %b %b %b %b %b", p1, p2, p3, p4, p5, q6[7:0], q7[7:0]);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "T x0z0001x x0z0001x x0z10z11 x0z000z1 x0z0001z x0z0001x x0z0001z",
            "T z01x1z0x 1z0x0z10",
            "T x0z000z1 x0z000z1 x0zz00z1 x0z000z1 0zz00011 x0z000z1 0zz00011",
            "T x0z00011 x0z00011 x0zz00z1 x0z00011 x0z00011 x0z00011 x0z00011",
        ],
        "{text}"
    );
}

/// A 1-bit local, which a run-time store replaces whole or not at all.
#[test]
fn run_time_stores_into_1_bit_locals_write_the_value() {
    let (got, text) = lines(
        "one",
        r#"
module top;
  logic x; int k; logic d; logic o1, o2, o3;
  function automatic logic g1(logic x, int k, logic d); logic [0:0] y; y = x; y[k] = d; return y; endfunction
  function automatic [3:3] g2(input [0:0] x, input int k, input logic d); g2 = x; g2[k + 3] = d; endfunction
  function automatic logic [0:0] g3(logic [0:0] x, int k, logic d); g3 = x; g3[k +: 1] = d; endfunction
  always_comb begin o1 = g1(x, k, d); o2 = g2(x, k, d); o3 = g3(x, k, d); end
  initial begin
    x = 0; k = 0; d = 1'bx; #1 $display("T %b %b %b", o1, o2, o3);
    d = 1'bz; #1 $display("T %b %b %b", o1, o2, o3);
    d = 1; #1 $display("T %b %b %b", o1, o2, o3);
    x = 1'bz; k = 1; #1 $display("T %b %b %b", o1, o2, o3);
    x = 1; k = -1; d = 0; #1 $display("T %b %b %b", o1, o2, o3);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(got, ["T x x x", "T z z z", "T 1 1 1", "T z z z", "T 1 1 1"], "{text}");
}
