//! §7.4.6, §11.5.1, §23.2.3: a part-select of a multi-dimensional packed
//! parameter in a constant expression selects elements, not bits. `Q[7:0]`
//! of a `logic [255:0][2:0]` localparam is 24 bits; it gave the low 8 bits,
//! zero-extended, both in a localparam initializer and in a parameter
//! override (`.P(Q[7:0])`, the shape of OpenTitan's prim_lfsr testbench,
//! where the child's permutation then had repeated indexes).
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let mut out: Vec<String> = simulate(src, 100)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect();
    out.sort();
    out
}

#[test]
fn constant_part_select_of_packed_array_parameter_selects_elements() {
    let out = lines(
        r#"
package p;
  localparam logic [7:0][3:0] PQ = 32'h76543210;
endpackage
module dut #(parameter int N = 4, localparam int W = $clog2(N),
             parameter logic [N-1:0][W-1:0] P = '0) ();
  initial $display("T|%m N=%0d bits=%0d P=%h", N, $bits(P), P);
endmodule
module top;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t;
  localparam logic [255:0][2:0] Q = 768'hfac688;
  localparam logic [23:0] A = Q[7:0];
  localparam int B = $bits(Q[7:0]);
  localparam logic [23:0] U = Q[0+:8];
  localparam logic [23:0] D = Q[7-:8];
  localparam logic [5:0] MID = Q[3:2];
  localparam logic [0:7][3:0] R = 32'h01234567;
  localparam logic [7:0] R12 = R[1:2];
  localparam s_t [3:0] SA = 32'h44332211;
  localparam logic [15:0] SS = SA[2:1];
  localparam logic [1:0][3:0][1:0] M = 16'hb4e1;
  localparam logic [3:0] M1 = M[1][2:1];
  localparam logic [11:0] PQS = p::PQ[6:4];
  localparam logic [7:0] V8 = 8'ha5;
  localparam logic [3:0] V8S = V8[5:2];
  dut #(.N(8), .P(Q[7:0])) u8();
  dut #(.N(5), .P(Q[4:0])) u5();
  for (genvar k = 5; k <= 6; k++) begin : g
    localparam logic [7:0][2:0] G = 24'hfac688;
    dut #(.N(k), .P(G[k-1:0])) u();
  end
  initial $display("T|A=%h B=%0d U=%h D=%h MID=%h R12=%h SS=%h M1=%h PQS=%h V8S=%h",
                   A, B, U, D, MID, R12, SS, M1, PQS, V8S);
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "T|A=fac688 B=24 U=fac688 D=fac688 MID=1a R12=12 SS=3322 M1=d PQS=654 V8S=9",
            "T|top.g[5].u N=5 bits=15 P=4688",
            "T|top.g[6].u N=6 bits=18 P=2c688",
            "T|top.u5 N=5 bits=15 P=4688",
            "T|top.u8 N=8 bits=24 P=fac688",
        ],
        "{out:?}"
    );
}
