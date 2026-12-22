// §7.4.1, §7.2.1, §11.5.1: a function reads members of the elements of a
// packed-array-of-packed-struct formal (`map[i].valid`). See
// formal_struct_elem_member.rs.
package fsem_pkg;
  typedef struct packed {
    logic        valid;
    logic [31:0] first;
    logic [31:0] last;
  } rng_t;
  typedef rng_t [9:0] rmap_t;
  typedef struct packed {
    logic signed [3:0] s;
    struct packed {
      logic [1:0]        p;
      logic signed [2:0] q;
    } n;
  } sn_t;
  typedef struct packed {
    bit [3:0] a;
    bit [3:0] b;
  } bs_t;

  // A descending range, as an efuse shadow-range map is scanned.
  function automatic logic contains(rng_t [9:0] m, int unsigned w);
    for (int i = 0; i < 10; i++)
      if (m[i].valid && w >= m[i].first && w <= m[i].last) return 1'b1;
    return 1'b0;
  endfunction
  // The formal's type is a typedef of the array.
  function automatic logic [31:0] first_of(rmap_t m, integer i);
    return m[i].first;
  endfunction
  function automatic logic [31:0] last_c(rng_t [9:0] m);
    return m[3].last;
  endfunction
  // An ascending range; the signed member sign-extends.
  function automatic logic signed [7:0] s_asc(sn_t [0:3] a, integer i);
    return a[i].s;
  endfunction
  // Ranges that do not start at 0, with a nested (signed) member.
  function automatic logic signed [7:0] q_off(sn_t [5:2] a, integer i);
    return a[i].n.q;
  endfunction
  function automatic logic [1:0] p_off_asc(sn_t [2:5] a, integer i);
    return a[i].n.p;
  endfunction
  function automatic logic [3:0] s_x(sn_t [0:3] a, logic [3:0] i);
    return a[i].s;
  endfunction
  function automatic logic [3:0] b_two(bs_t [3:0] a, integer i);
    return a[i].b;
  endfunction
endpackage

module fsem_check;
  import fsem_pkg::*;

  localparam rng_t [9:0] MAP = '{
    '{valid: 1'b1, first: 32'd100, last: 32'd120},
    '{valid: 1'b0, first: 32'd0,   last: 32'd1000},
    '{valid: 1'b1, first: 32'd7,   last: 32'd9},
    '{valid: 1'b0, first: 32'd0,   last: 32'd0},
    '{valid: 1'b1, first: 32'd300, last: 32'd310},
    '{valid: 1'b0, first: 32'd0,   last: 32'd0},
    '{valid: 1'b0, first: 32'd0,   last: 32'd0},
    '{valid: 1'b1, first: 32'd50,  last: 32'd55},
    '{valid: 1'b0, first: 32'd0,   last: 32'd0},
    '{valid: 1'b1, first: 32'd1,   last: 32'd2}
  };

  rng_t [11:0] big;
  sn_t [0:3] asc;
  sn_t [5:2] off;
  sn_t [2:5] offa;
  bs_t [3:0] two;
  logic clk = 0;
  int unsigned w;
  integer i, ia, io, ip, it;
  logic [3:0] xi;
  logic hit_p, hit_s;
  logic [31:0] f, l;
  logic signed [7:0] sa, qo;
  logic [1:0] po;
  logic [3:0] sx, bt;

  // Called from a process, so the calls are inlined.
  always @(posedge clk) begin
    hit_p <= contains(MAP, w);
    hit_s <= contains(big[10:1], w);
    f     <= first_of(MAP, i);
    l     <= last_c(big[11:2]);
    sa    <= s_asc(asc, ia);
    qo    <= q_off(off, io);
    po    <= p_off_asc(offa, ip);
    sx    <= s_x(asc, xi);
    bt    <= b_two(two, it);
  end

  task automatic step(input string tag);
    #1 clk = 1;
    #1 clk = 0;
    $display("%s: w=%0d hit=%b%b f=%0d l=%0d sa=%h qo=%h po=%b sx=%h bt=%h", tag, w, hit_p,
             hit_s, f, l, sa, qo, po, sx, bt);
  endtask

  // An index outside the declared range, below it, or with x bits.
  task automatic bad(input string tag);
    #1 clk = 1;
    #1 clk = 0;
    $display("%s: unknown f=%b sa=%b qo=%b po=%b sx=%b bt=%h", tag, $isunknown(f),
             $isunknown(sa), $isunknown(qo), $isunknown(po), $isunknown(sx), bt);
  endtask

  initial begin
    for (int k = 0; k < 12; k++)
      big[k] = '{valid: k[0], first: 32'(k * 10), last: 32'(k * 10 + 4)};
    asc  = '{'{s: -4'sd3, n: '{p: 2'd1, q: 3'sd2}}, '{s: 4'sd5,  n: '{p: 2'd2, q: -3'sd1}},
             '{s: -4'sd8, n: '{p: 2'd3, q: 3'sd3}}, '{s: 4'sd7,  n: '{p: 2'd0, q: -3'sd4}}};
    off  = asc;
    offa = asc;
    two  = '{'{a: 4'h1, b: 4'h2}, '{a: 4'h3, b: 4'h4}, '{a: 4'h5, b: 4'h6}, '{a: 4'h7, b: 4'h8}};
    for (int k = 0; k < 10; k++) begin
      w  = 32'(k * 37 % 320);
      i  = k;
      ia = k % 4;
      io = 2 + k % 4;
      ip = 5 - k % 4;
      it = (k + 1) % 4;
      xi = 4'(k % 4);
      step($sformatf("r%0d", k));
    end
    i = 10; ia = 4; io = 6; ip = 1; it = 4; xi = 4'd4;
    bad("above");
    i = -1; ia = -1; io = 1; ip = 6; it = -1; xi = 4'd15;
    bad("below");
    i = 'x; ia = 'x; io = 32'b1x; ip = 32'bz1; it = 32'bx0; xi = 4'b0x1x;
    bad("xz");
    $display("FORMAL_STRUCT_ELEM_MEMBER_DONE");
    $finish;
  end
endmodule
