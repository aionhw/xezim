//! Issue #2920: selects below an element of an unpacked array of structs
//! must reach the member's packed/unpacked dimensions, and a string-array
//! element below such an element must support character stores (§7.2,
//! §7.4.4, §7.4.5, §11.5.1, §6.16).

use xezim::simulate;

const DESIGN: &str = r#"
`define MWE_CHK(id, got, exp) \
  begin \
    checks++; \
    if ((got) !== (exp)) begin \
      fails++; \
      $display("FAIL %s got=%h exp=%h", id, got, exp); \
    end \
  end

typedef struct packed {
  logic [7:0] hi;
  logic [7:0] lo;
} ps_t;

typedef struct {
  logic [7:0] b;
} us_t;

typedef struct {
  logic [15:0]          f1;
  logic [3:0][7:0]      f2;
  logic [1:0][3:0][7:0] f3;
  logic [15:0]          u1 [0:1];
  logic [7:0]           u2 [0:1][0:1];
  int                   i1;
  int                   ia [0:1];
  ps_t                  ps;
  ps_t                  psa [0:1];
  us_t                  us;
  us_t                  usa [0:1];
  string                st;
  string                sta [0:1];
} rec_t;

class item;
  int id;
endclass

class baseline;
  logic [15:0] vrf [0:3];
  bit [7:0]    dq [];
  bit [3:0]    pid [0:2], prv [0:2];
  int          cnt [int];
  item         it [0:1];
  mailbox #(item) mb = new;

  function int go(int r);
    int failures;
    item t;
    int i;
    failures = 0;
    t = new;
    i = 5;

    this.vrf[r] = 0;
    this.vrf[r][i] = 1'b1;
    if (vrf[r] !== 16'h0020) begin
      failures++;
      $display("FAIL A1 this.vrf[r][i] got=%h exp=0020", vrf[r]);
    end

    vrf[r] = 0;
    vrf[r][i] = 1'b1;
    if (vrf[r] !== 16'h0020) begin
      failures++;
      $display("FAIL A2 vrf[r][i] got=%h exp=0020", vrf[r]);
    end

    {pid[0], prv[2]} = 8'ha5;
    if (pid[0] !== 4'ha) begin
      failures++;
      $display("FAIL A3 pid[0] got=%h exp=a", pid[0]);
    end
    if (prv[2] !== 4'h5) begin
      failures++;
      $display("FAIL A3 prv[2] got=%h exp=5", prv[2]);
    end

    if (mb.try_put(t) != 1) begin
      failures++;
      $display("FAIL A4 mb.try_put");
    end
    if (mb.try_get(it[r]) != 1) begin
      failures++;
      $display("FAIL A4 mb.try_get");
    end
    if (it[r] != t) begin
      failures++;
      $display("FAIL A4 it[r] handle");
    end

    if ($sscanf("55", "%d", cnt[5]) != 1) begin
      failures++;
      $display("FAIL A5 sscanf count");
    end
    if (cnt.exists(5) != 1) begin
      failures++;
      $display("FAIL A5 cnt.exists(5)");
    end
    if (cnt[5] != 55) begin
      failures++;
      $display("FAIL A5 cnt[5] got=%0d exp=55", cnt[5]);
    end

    return failures;
  endfunction
endclass

class holder;
  rec_t        mem [0:1];
  rec_t        owt;
  ps_t         psa [0:1];
  logic [15:0] vrf [0:3];
endclass

class P #(int W = 4);
  static logic [W-1:0] s [0:2];
  int q [0:3];
endclass

class E extends P #(12);
endclass

typedef P #(12) P12;

module top;
  int checks = 0;
  int fails  = 0;

  holder c;
  rec_t  gmem [0:1];
  rec_t  gowt;
  ps_t   gpsa [0:1];
  string sarr [0:1];
  string ssc;

  baseline bl;
  int      q [0:3];
  P12      h;
  E        e;
  logic [11:0] c_arr [0:2];

  initial begin
    c = new();

    bl = new();
    fails += bl.go(1);

    bl.vrf[2] = 0;
    bl.vrf[2][3] = 1'b1;
    `MWE_CHK("A6 bl.vrf[2][3]", bl.vrf[2], 16'h0008)

    bl.dq = new[2];
    bl.dq[1][3] = 1'b1;
    `MWE_CHK("A7 bl.dq[1][3]", bl.dq[1], 8'h08)

    h = new();
    e = new();

    P#(12)::s[0] = 12'habc;
    P#(12)::s[1] = 12'hdef;
    P#(12)::s[2] = 12'h123;
    c_arr = P#(12)::s;
    `MWE_CHK("A8a copy s[0]", c_arr[0], 12'habc)
    `MWE_CHK("A8b copy s[1]", c_arr[1], 12'hdef)
    `MWE_CHK("A8c copy s[2]", c_arr[2], 12'h123)

    `MWE_CHK("A9 e.s[1]", e.s[1], 12'hdef)

    P#(12)::s = '{12'h111, 12'h222, 12'h333};
    `MWE_CHK("A10a pattern s[0]", P#(12)::s[0], 12'h111)
    `MWE_CHK("A10b pattern h.s[2]", h.s[2], 12'h333)

    P12::s[1] = 12'h777;
    `MWE_CHK("A11 P12::s[1]", P#(12)::s[1], 12'h777)

    h.q[2] = 5;
    `MWE_CHK("A12a h.q[2]", h.q[2], 5)
    `MWE_CHK("A12b module q[2]", q[2], 0)

    c.mem[0].u1[1] = 16'h0;
    c.mem[0].u1[1][5] = 1'b1;
    `MWE_CHK("B1 c.mem[0].u1[1][5]", c.mem[0].u1[1], 16'h0020)

    c.mem[0].u1[1] = 16'h0;
    c.mem[0].u1[1][7:4] = 4'hf;
    `MWE_CHK("B2 c.mem[0].u1[1][7:4]", c.mem[0].u1[1], 16'h00f0)

    c.mem[0].f2 = 32'h0;
    c.mem[0].f2[2][5] = 1'b1;
    `MWE_CHK("B3 c.mem[0].f2[2][5]", c.mem[0].f2[2], 8'h20)

    c.mem[0].f3 = 64'h0;
    c.mem[0].f3[1][2][5] = 1'b1;
    `MWE_CHK("B4 c.mem[0].f3[1][2][5]", c.mem[0].f3[1][2], 8'h20)

    c.mem[0].u2[1][1] = 8'h0;
    c.mem[0].u2[1][1][5] = 1'b1;
    `MWE_CHK("B5 c.mem[0].u2[1][1][5]", c.mem[0].u2[1][1], 8'h20)

    c.mem[0].ia[1] = 0;
    c.mem[0].ia[1][5] = 1'b1;
    `MWE_CHK("B6 c.mem[0].ia[1][5]", c.mem[0].ia[1], 32'h20)

    c.mem[0].ps = 16'h0;
    c.mem[0].ps.hi[5] = 1'b1;
    `MWE_CHK("B7 c.mem[0].ps.hi[5]", c.mem[0].ps.hi, 8'h20)

    c.mem[0].psa[1] = 16'h0;
    c.mem[0].psa[1].hi[5] = 1'b1;
    `MWE_CHK("B8 c.mem[0].psa[1].hi[5]", c.mem[0].psa[1].hi, 8'h20)

    c.mem[0].u1[1] = 16'h0020;
    `MWE_CHK("B9 c.mem[0].u1[1][5] read", c.mem[0].u1[1][5], 1'b1)

    c.mem[0].f2 = 32'hdeadbeef;
    `MWE_CHK("C1 c.mem[0].f2 whole", c.mem[0].f2, 32'hdeadbeef)
    `MWE_CHK("C2 c.mem[0].f2[2] read", c.mem[0].f2[2], 8'had)

    c.mem[0].f3 = 64'h1122334455667788;
    `MWE_CHK("C3 c.mem[0].f3 whole", c.mem[0].f3, 64'h1122334455667788)
    `MWE_CHK("C4 c.mem[0].f3[1][2] read", c.mem[0].f3[1][2], 8'h22)

    c.mem[0].ps = 16'hbeef;
    `MWE_CHK("C5 c.mem[0].ps whole", c.mem[0].ps, 16'hbeef)
    `MWE_CHK("C6 c.mem[0].ps.hi read", c.mem[0].ps.hi, 8'hbe)

    c.mem[0].psa[1] = 16'hcafe;
    `MWE_CHK("C7 c.mem[0].psa[1] whole", c.mem[0].psa[1], 16'hcafe)
    `MWE_CHK("C8 c.mem[0].psa[1].hi read", c.mem[0].psa[1].hi, 8'hca)

    c.mem[0].sta[1] = "abc";
    `MWE_CHK("D1 c.mem[0].sta[1] whole", {8'h0, c.mem[0].sta[1][0]}, 16'h0061)
    c.mem[0].sta[1][0] = "Z";
    `MWE_CHK("D2 c.mem[0].sta[1][0]", {8'h0, c.mem[0].sta[1][0]}, 16'h005a)
    c.mem[0].sta[1][1] = "Y";
    `MWE_CHK("D3 c.mem[0].sta[1][1]", {8'h0, c.mem[0].sta[1][1]}, 16'h0059)

    gmem[0].sta[1] = "abc";
    `MWE_CHK("D4 gmem[0].sta[1] whole", {8'h0, gmem[0].sta[1][0]}, 16'h0061)
    gmem[0].sta[1][0] = "Z";
    `MWE_CHK("D5 gmem[0].sta[1][0]", {8'h0, gmem[0].sta[1][0]}, 16'h005a)
    gmem[0].sta[1][1] = "Y";
    `MWE_CHK("D6 gmem[0].sta[1][1]", {8'h0, gmem[0].sta[1][1]}, 16'h0059)

    c.mem[0].f1 = 16'h0;
    c.mem[0].f1[5] = 1'b1;
    `MWE_CHK("E1 c.mem[0].f1[5]", c.mem[0].f1, 16'h0020)

    c.mem[0].i1 = 0;
    c.mem[0].i1[5] = 1'b1;
    `MWE_CHK("E2 c.mem[0].i1[5]", c.mem[0].i1, 32'h20)

    c.mem[0].ps = 16'h0;
    c.mem[0].ps[5] = 1'b1;
    `MWE_CHK("E3 c.mem[0].ps[5]", c.mem[0].ps, 16'h0020)

    c.mem[0].us.b = 8'h0;
    c.mem[0].us.b[5] = 1'b1;
    `MWE_CHK("E4 c.mem[0].us.b[5]", c.mem[0].us.b, 8'h20)

    c.mem[0].usa[1].b = 8'h0;
    c.mem[0].usa[1].b[5] = 1'b1;
    `MWE_CHK("E5 c.mem[0].usa[1].b[5]", c.mem[0].usa[1].b, 8'h20)

    c.owt.u1[1] = 16'h0;
    c.owt.u1[1][5] = 1'b1;
    `MWE_CHK("E6 c.owt.u1[1][5]", c.owt.u1[1], 16'h0020)

    c.owt.f2 = 32'h0;
    c.owt.f2[2][5] = 1'b1;
    `MWE_CHK("E7 c.owt.f2[2][5]", c.owt.f2[2], 8'h20)

    c.owt.ps = 16'h0;
    c.owt.ps.hi[5] = 1'b1;
    `MWE_CHK("E8 c.owt.ps.hi[5]", c.owt.ps.hi, 8'h20)

    c.owt.sta[1] = "abc";
    c.owt.sta[1][0] = "Z";
    `MWE_CHK("E9 c.owt.sta[1][0]", {8'h0, c.owt.sta[1][0]}, 16'h005a)

    c.psa[1] = 16'h0;
    c.psa[1].hi[5] = 1'b1;
    `MWE_CHK("E10 c.psa[1].hi[5]", c.psa[1].hi, 8'h20)

    c.vrf[1] = 16'h0;
    c.vrf[1][5] = 1'b1;
    `MWE_CHK("E11 c.vrf[1][5]", c.vrf[1], 16'h0020)

    c.mem[0].st = "abc";
    c.mem[0].st[0] = "Z";
    `MWE_CHK("E12 c.mem[0].st[0]", {8'h0, c.mem[0].st[0]}, 16'h005a)

    gmem[0].u1[1] = 16'h0;
    gmem[0].u1[1][5] = 1'b1;
    `MWE_CHK("E13 gmem[0].u1[1][5]", gmem[0].u1[1], 16'h0020)

    gmem[0].f2 = 32'h0;
    gmem[0].f2[2][5] = 1'b1;
    `MWE_CHK("E14 gmem[0].f2[2][5]", gmem[0].f2[2], 8'h20)

    gmem[0].ia[1] = 0;
    gmem[0].ia[1][5] = 1'b1;
    `MWE_CHK("E15 gmem[0].ia[1][5]", gmem[0].ia[1], 32'h20)

    gmem[0].ps = 16'h0;
    gmem[0].ps.hi[5] = 1'b1;
    `MWE_CHK("E16 gmem[0].ps.hi[5]", gmem[0].ps.hi, 8'h20)

    gmem[0].psa[1] = 16'h0;
    gmem[0].psa[1].hi[5] = 1'b1;
    `MWE_CHK("E17 gmem[0].psa[1].hi[5]", gmem[0].psa[1].hi, 8'h20)

    gmem[0].f2 = 32'hdeadbeef;
    `MWE_CHK("E18 gmem[0].f2[2] read", gmem[0].f2[2], 8'had)

    gmem[0].ps = 16'hbeef;
    `MWE_CHK("E19 gmem[0].ps.hi read", gmem[0].ps.hi, 8'hbe)

    gmem[0].psa[1] = 16'hcafe;
    `MWE_CHK("E20 gmem[0].psa[1].hi read", gmem[0].psa[1].hi, 8'hca)

    sarr[1] = "abc";
    sarr[1][0] = "Z";
    `MWE_CHK("E21 sarr[1][0]", {8'h0, sarr[1][0]}, 16'h005a)

    ssc = "abc";
    ssc[0] = "Z";
    `MWE_CHK("E22 ssc[0]", {8'h0, ssc[0]}, 16'h005a)

    gowt.sta[1] = "abc";
    gowt.sta[1][0] = "Z";
    `MWE_CHK("E23 gowt.sta[1][0]", {8'h0, gowt.sta[1][0]}, 16'h005a)

    gpsa[1] = 16'h0;
    gpsa[1].hi[5] = 1'b1;
    `MWE_CHK("E24 gpsa[1].hi[5]", gpsa[1].hi, 8'h20)

    $display("MWE checks=%0d fails=%0d", checks, fails);
    if (fails == 0) begin
      $display("TEST_PASS");
    end else begin
      $display("TEST_FAIL count=%0d", fails);
    end
    $finish;
  end
endmodule
"#;

#[test]
fn struct_array_select_member_shapes_pass() {
    let result = simulate(DESIGN, 100).expect("simulation failed");
    let messages: Vec<String> = result
        .output
        .iter()
        .map(|line| line.message.clone())
        .collect();

    assert!(
        messages.iter().any(|message| message == "TEST_PASS"),
        "missing TEST_PASS: {messages:?}"
    );
    assert!(
        !messages.iter().any(|message| message.starts_with("FAIL")),
        "unexpected FAIL: {messages:?}"
    );
}
