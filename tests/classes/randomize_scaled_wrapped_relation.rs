//! §18.5, §11.4.3, §11.8.2: a scaled variable compared at its own width
//! wraps there, so `t * 8 <= 5000` on an `int unsigned t` holds for
//! `t` in `[j·2^29, j·2^29 + 625]`, j = 0..7. The solver listed the
//! solutions of a scaled relation value by value and gave up on a target
//! wider than 64 values, so with nothing else bounding `t` it guessed
//! 32-bit values and `randomize()` returned 0. A factor with an offset
//! (`t * (p + 1) <= maxc`, OpenTitan's rv_timer `ticks_c`) was not linear
//! at all and failed the same way. A 16- or 24-bit `t` and `t + t` were
//! right. Every check is the constraint itself, at its own width.

use xezim::simulate;

#[test]
fn scaled_and_offset_products_solve() {
    let src = r#"
typedef bit [31:0] uint;
class mul8;  rand uint t; constraint k { t * 8 <= 5000; }
  function bit check(); return 32'(t * 8) <= 5000; endfunction endclass
class mul2;  rand uint t; constraint k { t * 2 <= 5000; }
  function bit check(); return 32'(t * 2) <= 5000; endfunction endclass
class shl3;  rand uint t; constraint k { t << 3 <= 5000; }
  function bit check(); return 32'(t << 3) <= 5000; endfunction endclass
class neg8;  rand uint t; constraint k { -8 * t <= 5000; }
  function bit check(); return 32'(-8 * t) <= 5000; endfunction endclass
class high;  rand uint t; constraint k { t * 8 >= 32'hffff_ff00; }
  function bit check(); return 32'(t * 8) >= 32'hffff_ff00; endfunction endclass
class window; rand uint t; constraint k { t * 8 + 3 < 5000; t * 8 > 4000; }
  function bit check(); return 32'(t * 8 + 3) < 5000 && 32'(t * 8) > 4000; endfunction endclass
class wide;  rand bit [63:0] t; constraint k { t * 8 <= 5000; }
  function bit check(); return 64'(t * 8) <= 5000; endfunction endclass
class offset; rand uint p, t; bit [63:0] maxc = 5000;
  constraint k { solve p before t; (t * (p + 1)) <= maxc; }
  function bit check(); return 64'(t * (p + 1)) <= maxc; endfunction endclass
class offset_free; rand uint p, t; bit [63:0] maxc = 5000;
  constraint k { (t * (p + 1)) <= maxc; }
  function bit check(); return 64'(t * (p + 1)) <= maxc; endfunction endclass
class offset_arr; rand bit [0:0] en; rand uint prescale[1], ticks[1]; bit [63:0] maxc = 5000;
  constraint e { |en == 1'b1; }
  constraint k { solve prescale before ticks;
    foreach (ticks[i]) if (en[i]) (ticks[i] * (prescale[i] + 1)) <= maxc; }
  function bit check(); return 64'(ticks[0] * (prescale[0] + 1)) <= maxc; endfunction endclass
module top;
  initial begin
    mul8 a = new; mul2 b = new; shl3 c = new; neg8 d = new; high e = new;
    window f = new; wide g = new; offset h = new; offset_free i = new; offset_arr j = new;
    int ok[10], good[10];
    repeat (20) begin
      ok[0] += a.randomize(); good[0] += a.check();
      ok[1] += b.randomize(); good[1] += b.check();
      ok[2] += c.randomize(); good[2] += c.check();
      ok[3] += d.randomize(); good[3] += d.check();
      ok[4] += e.randomize(); good[4] += e.check();
      ok[5] += f.randomize(); good[5] += f.check();
      ok[6] += g.randomize(); good[6] += g.check();
      ok[7] += h.randomize(); good[7] += h.check();
      ok[8] += i.randomize(); good[8] += i.check();
      ok[9] += j.randomize(); good[9] += j.check();
    end
    $display("ok=%p", ok);
    $display("good=%p", good);
  end
endmodule
"#;
    let sim = simulate(src, 1000).expect("simulate failed");
    let out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    let all = "'{20, 20, 20, 20, 20, 20, 20, 20, 20, 20}";
    assert_eq!(out, [format!("ok={all}"), format!("good={all}")]);
}
