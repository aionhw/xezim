//! IEEE 1800-2023 §23.3.3, §6.6.3, §9.4.2: an input port takes its actual's
//! value at time 0, so `always @(port)` runs once then, also for a
//! `tri0`/`tri1` port tied to its pull value and for a port connected to a
//! concatenation. Expected outputs match Verilator, and Icarus Verilog where
//! an x at time 0 matters.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 1000).expect("simulate failed");
    let out = sim.output.iter().map(|o| o.message.clone());
    out.filter(|l| l.starts_with("T|")).collect()
}

#[test]
fn pulled_port_tied_to_a_constant_wakes_its_readers() {
    let src = r#"
module m (a, b);
  input a, b;
  tri0 a;
  tri1 b;
  reg ad, bd;
  always @(a) ad <= a;
  always @(b) bd <= b;
endmodule
module top;
  m same (1'b0, 1'b1);
  m other (1'b1, 1'b0);
  initial #1 $display("T|%b%b %b%b", same.ad, same.bd, other.ad, other.bd);
endmodule
"#;
    assert_eq!(lines(src), ["T|01 10"]);
}

#[test]
fn concatenation_on_a_port_wakes_its_readers() {
    let src = r#"
module m #(int W = 2) (input [W-1:0] v);
  reg [W-1:0] blocking, nonblocking;
  always @(v) blocking = v;
  always @(v) begin nonblocking <= v; end
endmodule
module top;
  reg r = 1;
  wire k = 1'b0;
  wire [79:0] w = 80'h123456789abcdef01234;
  m two ({1'b1, k});
  m nets ({k, r});
  m repeated ({2{r}});
  m #(88) wide ({8'h5a, w});
  initial begin
    #1 $display("T|%b %b %b %h", two.blocking, nets.blocking, repeated.blocking, wide.blocking);
    $display("T|%b %b %b %h", two.nonblocking, nets.nonblocking, repeated.nonblocking,
             wide.nonblocking);
    r = 0;
    #1 $display("T|%b %b", nets.blocking, repeated.nonblocking);
  end
endmodule
"#;
    let time0 = "T|10 01 11 5a123456789abcdef01234";
    assert_eq!(lines(src), [time0, time0, "T|00 00"]);
}

#[test]
fn concatenation_port_update_is_one_event() {
    let src = r#"
module m (input [1:0] v, input bit [1:0] z);
  int runs = 0, zeros = 0, scans = 0;
  always @(v) runs = runs + 1;
  always @(z) zeros = zeros + 1;
  always @(v or z) scans = scans + 1;
endmodule
module top;
  reg j, k = 0;
  bit p, q;
  m known ({1'b0, k}, {p, q});
  m unknown ({j, j}, {p, q});
  initial begin
    #1 $display("T|%0d %0d %0d", known.runs, known.zeros, known.scans);
    $display("T|%0d %0d %0d", unknown.runs, unknown.zeros, unknown.scans);
    k = 1;
    #1 $display("T|%0d %0d %0d", known.runs, known.zeros, known.scans);
  end
endmodule
"#;
    assert_eq!(lines(src), ["T|1 0 1", "T|0 0 0", "T|2 0 2"]);
}

#[test]
fn select_of_a_concatenated_port_sees_its_first_update() {
    let src = r#"
module m (input [1:0] v, input [79:0] w);
  bit sel = 0;
  int one = 0, wide = 0, rising = 0, sum = 0;
  always @(v[sel]) one = one + 1;
  always @(w[sel+:70]) wide = wide + 1;
  always @(posedge v[sel]) rising = rising + 1;
  always @(v[sel] ^ sel) sum = sum + 1;
endmodule
module top;
  reg r = 0, u;
  m known ({1'b1, r}, {{79{r}}, 1'b1});
  m unknown ({1'b1, u}, {80{u}});
  initial begin
    #1 $display("T|%0d %0d %0d %0d", known.one, known.wide, known.rising, known.sum);
    $display("T|%0d %0d %0d %0d", unknown.one, unknown.wide, unknown.rising, unknown.sum);
  end
endmodule
"#;
    assert_eq!(lines(src), ["T|1 1 0 1", "T|0 0 0 0"]);
}

#[test]
fn replication_event_follows_its_operand() {
    let src = r#"
module top;
  reg r = 1;
  int runs = 0;
  always @({2{r}}) runs = runs + 1;
  initial begin
    #1 r = 0;
    #1 r = 1;
    #1 $display("T|%0d", runs);
  end
endmodule
"#;
    assert_eq!(lines(src), ["T|2"]);
}
