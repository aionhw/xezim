//! IEEE 1800-2023 §10.6.2: `force` / `release` of a bit- or part-select of
//! a net. The forced bits hold against the net's drivers (also against a
//! driver change in the same time step), and a release hands just those
//! bits back to the drivers. Such a force used to degrade to a plain write.
//! Expected values come from the reference simulator.
use xezim::simulate;

fn t_lines(sim: &xezim::compiler::Simulator) -> Vec<String> {
    sim.output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

/// The audit repro.
#[test]
fn force_release_net_bits_audit_repro() {
    const SRC: &str = r#"
module rfb;
  logic [3:0] a = 4'hf, b = 4'h0;
  wire [7:0] w;
  assign w = {a, b};
  initial begin
    #1 force w[0] = 1'b1;
    force w[7:6] = 2'b00;
    #1 $display("T|r1|w=%b", w);
    release w[0];
    #1 $display("T|r2|w=%b", w);
    release w[7:6];
    #1 $display("T|r3|w=%b", w);
  end
endmodule
"#;
    let sim = simulate(SRC, 1000000).expect("sim");
    assert_eq!(
        t_lines(&sim),
        ["T|r1|w=00110001", "T|r2|w=00110000", "T|r3|w=11110000",],
    );
}

/// The audit repro for the same time step.
#[test]
fn force_net_bit_against_same_step_driver_change() {
    const SRC: &str = r#"
module ffb2;
  logic [3:0] a = 0, b = 0;
  wire [7:0] w;
  assign w = {a, b};
  initial begin
    #1 force w[0] = 1'b1;
    a = 4'hf;
    #1 $display("T|10.6.2|w=%b", w);
  end
endmodule
"#;
    let sim = simulate(SRC, 1000000).expect("sim");
    assert_eq!(t_lines(&sim), ["T|10.6.2|w=11110001",],);
}

/// An expression right-hand side that keeps tracking, non-zero-based and
/// ascending ranges, an indexed part-select, a whole-net force over a bit
/// force, overlapping forces and partial releases.
#[test]
fn force_net_select_shapes() {
    const SRC: &str = r#"
module frc1;
  logic [3:0] a = 4'h0, b = 4'h0;
  wire [7:0] w; assign w = {a, b};
  wire [15:8] h; assign h = {a, b};
  wire [0:7] u; assign u = {a, b};
  logic [1:0] s = 2'b10;
  wire [7:0] m; assign m = {a, b};
  initial begin
    #1 force w[3:2] = s;          // expression RHS
    force h[9] = 1'b1;            // non-zero LSB
    force u[0:1] = 2'b11;         // ascending: MSB end
    force m[2 +: 3] = 3'b101;     // indexed part-select
    #1 $display("T|r1|w=%b h=%b u=%b m=%b", w, h, u, m);
    s = 2'b01; a = 4'h5;
    #1 $display("T|r2|w=%b h=%b u=%b m=%b", w, h, u, m);
    force w = 8'hff;              // whole force replaces the bit force
    #1 $display("T|r3|w=%b", w);
    release w;
    #1 $display("T|r4|w=%b", w);
    force w[0] = 1'b1;
    force w[1:0] = 2'b00;         // overlapping later force wins
    #1 $display("T|r5|w=%b", w);
    release w[1];
    b = 4'hf;
    #1 $display("T|r6|w=%b", w);
    release h[9]; release u[0:1]; release m[2 +: 3]; release w[3:2];
    #1 $display("T|r7|w=%b h=%b u=%b m=%b", w, h, u, m);
    release w[0];
    #1 $display("T|r8|w=%b", w);
  end
endmodule
"#;
    let sim = simulate(SRC, 1000000).expect("sim");
    assert_eq!(
        t_lines(&sim),
        [
            "T|r1|w=00001000 h=00000010 u=11000000 m=00010100",
            "T|r2|w=01010100 h=01010010 u=11010000 m=01010100",
            "T|r3|w=11111111",
            "T|r4|w=01010000",
            "T|r5|w=01010000",
            "T|r6|w=01011110",
            "T|r7|w=01011110 h=01011111 u=01011111 m=01011111",
            "T|r8|w=01011111",
        ],
    );
}

/// §10.6.2, §7.2.1: a member of a packed-struct net is a run of the net's
/// bits, forced like a part-select. Its force holds while the child's
/// continuous assignments to the members change on every clock, and its
/// release hands the member back to them. It used to be a plain write that
/// the next driver change overwrote, and a release left the forced value.
#[test]
fn force_packed_struct_net_member_holds_against_driver_changes() {
    const SRC: &str = r#"
package fm_p; typedef struct packed { logic a; logic b; } s_t; endpackage
module fm_drv(input clk, output fm_p::s_t o);
  logic q = 0;
  always_ff @(posedge clk) q <= ~q;
  assign o.a = q; assign o.b = ~q;
endmodule
module fm_top;
  logic clk = 0; always #5 clk = ~clk;
  wire fm_p::s_t w;
  fm_drv u(.clk, .o(w));
  initial begin
    #7 force w.a = 1'b1;
    repeat (3) #5 $display("T|f|w=%b", w);
    release w.a;
    #1 $display("T|r|w=%b", w);
    $finish;
  end
endmodule
"#;
    let sim = simulate(SRC, 1000).expect("sim");
    assert_eq!(
        t_lines(&sim),
        ["T|f|w=10", "T|f|w=11", "T|f|w=11", "T|r|w=01"],
    );
}

/// §10.6.2: nested members, an expression right-hand side that keeps
/// tracking, a member of an interface net, a release of one of two member
/// forces and a whole-net force over member forces.
#[test]
fn force_packed_struct_net_member_shapes() {
    const SRC: &str = r#"
package fs_p;
  typedef struct packed { logic [2:0] v; logic e; } h_t;
  typedef struct packed { logic a; h_t hdr; logic [3:0] d; } s_t;
endpackage
interface fs_ifc; wire fs_p::s_t w; endinterface
module fs_top;
  logic [8:0] src = 9'h0f0;
  logic [3:0] x = 4'h3;
  wire fs_p::s_t w;
  assign w = src;
  fs_ifc i();
  assign i.w = src;
  initial begin
    #1 force w.hdr.v = 3'b101;
    force w.d = x;
    force i.w.a = 1'b1;
    #1 $display("T|m1|w=%h i.w=%h", w, i.w);
    x = 4'h9; src = 9'h10f;
    #1 $display("T|m2|w=%h i.w=%h", w, i.w);
    release w.d;
    #1 $display("T|m3|w=%h", w);
    force w = 9'h000;
    #1 $display("T|m4|w=%h", w);
    release w; release i.w.a;
    #1 $display("T|m5|w=%h i.w=%h", w, i.w);
  end
endmodule
"#;
    let sim = simulate(SRC, 1000).expect("sim");
    assert_eq!(
        t_lines(&sim),
        [
            "T|m1|w=0b3 i.w=1f0",
            "T|m2|w=1a9 i.w=10f",
            "T|m3|w=1af",
            "T|m4|w=000",
            "T|m5|w=10f i.w=10f",
        ],
    );
}
