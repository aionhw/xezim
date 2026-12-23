//! §10.6.2: a forced net or variable keeps its forced value against every
//! driver until it is released. A 1-bit continuous connection (an output
//! port's connection to its parent signal, `assign y = a;`, a `buf`) runs
//! on the settle loop's gate lane, which wrote the destination directly.
//! Forcing the SOURCE of such a connection while its destination was forced
//! therefore overwrote the destination's force: `force tb.v = 0;` then
//! `force tb.dut.v = 'x;` left `tb.v` at x. A 2-bit connection kept the
//! force, and so did ordinary (non-force) changes of the source.

use std::process::Command;

fn run(src: &str) -> String {
    // Unique per call: these tests run as parallel threads of ONE process.
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_force_scalar_buf_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "tb",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .output()
        .expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
    text
}

/// The issue's case: forcing a 1-bit output port inside the instance does not
/// override the force on the parent variable it drives; the 2-bit port next
/// to it already behaved. Releasing the parent picks up the port's value.
#[test]
fn forcing_an_output_port_keeps_the_force_on_its_parent() {
    let text = run(r#"module c(output logic v, output logic [1:0] w);
  initial begin v = 1'b1; w = 2'b11; end
endmodule
module tb;
  logic v; logic [1:0] w;
  c dut(.v(v), .w(w));
  initial begin
    #1 force v = 1'b0; force w = 2'b00;
    #1 $display("A v=%b w=%b", v, w);
    force dut.v = 1'bx; force dut.w = 2'bxx;
    #1 $display("B v=%b w=%b dv=%b dw=%b", v, w, dut.v, dut.w);
    release v; release w;
    #1 $display("C v=%b w=%b", v, w);
    $finish;
  end
endmodule
"#);
    assert!(text.contains("A v=0 w=00"), "{text}");
    assert!(text.contains("B v=0 w=00 dv=x dw=xx"), "{text}");
    assert!(text.contains("C v=x w=xx"), "{text}");
}

/// The same for `assign` and `buf`: forcing the source to x or to a new
/// value leaves the forced net alone; releasing the net re-drives it.
#[test]
fn forcing_the_source_of_an_assign_or_buf_keeps_the_forced_net() {
    let text = run(r#"module tb;
  logic a = 0, b = 0; wire y, q, y1, q1;
  buf b1(y, a);
  assign q = a;
  buf b2(y1, b);
  assign q1 = b;
  initial begin
    #1 force y = 1'b0; force q = 1'b0; force y1 = 1'b0; force q1 = 1'b0;
    #1 force a = 1'bx; force b = 1'b1;
    #1 $display("F y=%b q=%b y1=%b q1=%b", y, q, y1, q1);
    release y; release q; release y1; release q1;
    #1 $display("R y=%b q=%b y1=%b q1=%b", y, q, y1, q1);
    $finish;
  end
endmodule
"#);
    assert!(text.contains("F y=0 q=0 y1=0 q1=0"), "{text}");
    assert!(text.contains("R y=x q=x y1=1 q1=1"), "{text}");
}

/// Guard: forcing the port first and its parent second, plain writes to a
/// port under a parent force, and releasing the port behave as before.
#[test]
fn other_orders_and_plain_writes_are_unchanged() {
    let text = run(r#"module c(output logic v, output logic [1:0] w);
  initial begin v = 1'b1; w = 2'b11; end
endmodule
module tb;
  logic v; logic [1:0] w;
  logic a = 1; wire z;
  assign z = a;
  c dut(.v(v), .w(w));
  initial begin
    #1 force dut.v = 1'b0; force dut.w = 2'b00;
    #1 $display("A v=%b w=%b dv=%b dw=%b", v, w, dut.v, dut.w);
    force v = 1'bx; force w = 2'bxx;
    #1 $display("B v=%b w=%b dv=%b dw=%b", v, w, dut.v, dut.w);
    release dut.v; release dut.w;
    #1 $display("C v=%b w=%b dv=%b dw=%b", v, w, dut.v, dut.w);
    release v; release w;
    #1 $display("D v=%b w=%b dv=%b dw=%b", v, w, dut.v, dut.w);
    force v = 1'b0; force z = 1'b0;
    #1 dut.v = 1'b1; a = 0; #1 a = 1;
    #1 $display("E v=%b dv=%b z=%b", v, dut.v, z);
    $finish;
  end
endmodule
"#);
    assert!(text.contains("A v=0 w=00 dv=0 dw=00"), "{text}");
    assert!(text.contains("B v=x w=xx dv=0 dw=00"), "{text}");
    assert!(text.contains("C v=x w=xx dv=0 dw=00"), "{text}");
    assert!(text.contains("D v=0 w=00 dv=0 dw=00"), "{text}");
    assert!(text.contains("E v=0 dv=1 z=0"), "{text}");
}

/// §23.3.3.2, §23.3.3.7: a force in an `initial` block below the top keeps to
/// the port it names, or to the net that the port joins. The variable or net
/// that a continuous assignment copies there keeps its own value.
#[test]
fn a_force_below_the_top_keeps_to_its_port() {
    let text = run(r#"module leaf(input logic [7:0] d, output [7:0] q); assign q = d; endmodule
module own(input wire [7:0] d);
  initial begin #1 force d = 8'h33; #2 release d; end
endmodule
module mid;
  logic [7:0] s = 8'hdc, p = 8'h7f; logic a = 0;
  wire [7:0] sq, pq, src, net;
  leaf u(s, sq); leaf v(p, pq); own w(net);
  buf b[7:0](src, {8{a}});
  assign net = src;
  initial begin
    #1 force u.d = 8'h33; force v.d[3:1] = 3'b001;
    #1 $display("F %h %h %h, %h %h %h, %h %h", s, u.d, sq, p, v.d, pq, src, net);
    #1 release u.d; release v.d[3:1];
    #1 $display("R %h %h %h, %h %h %h, %h %h", s, u.d, sq, p, v.d, pq, src, net);
  end
endmodule
module tb; mid i(); endmodule
"#);
    assert!(text.contains("F dc 33 33, 7f 73 73, 00 33"), "{text}");
    assert!(text.contains("R dc dc dc, 7f 7f 7f, 00 00"), "{text}");
}

/// §10.6.2: forcing a packed member must not modify the source of the
/// continuous assignment or another destination fed by that source.
#[test]
fn force_on_a_struct_member_keeps_the_source_independent() {
    let text = run(r#"
typedef struct packed { logic [3:0] we, nx; } fields_t;
module tb;
  logic [7:0] src = 8'h12, other;
  fields_t s;
  assign s = src;
  assign other = src;
  initial begin
    #1 force s.nx = 4'h9;
    #1 $display("forced %h %h %h", src, other, s);
    release s.nx;
    #1 $display("released %h %h %h", src, other, s);
    $finish;
  end
endmodule
"#);
    assert!(text.contains("forced 12 12 19"), "{text}");
    assert!(text.contains("released 12 12 12"), "{text}");
}

#[test]
fn forced_slice_tracks_unforced_bits_and_resumes_its_driver() {
    let text = run(r#"
module tb;
  logic [7:0] src = 8'h12, dst;
  assign dst = src;
  initial begin
    #1 force dst[3:0] = 4'h9;
    #1 src = 8'h34;
    #1 $display("changed %h %h", src, dst);
    release dst[3:0];
    #1 $display("released %h %h", src, dst);
    $finish;
  end
endmodule
"#);
    assert!(text.contains("changed 34 39"), "{text}");
    assert!(text.contains("released 34 34"), "{text}");
}
