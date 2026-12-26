//! IEEE 1800-2023 §7.2.1, §7.4, §8.4, §6.19: the probes an interpreted
//! statement skips, and the layout of a top-level packed variable it keeps.
//!
//! A read or write of a member of a packed struct declared in the top
//! module resolved the struct's type and laid it out again, copying it, on
//! every access. The deterministic `Simulator::type_clone_rows()` counter
//! (struct members copied or listed) is pinned across 2 and 80 rounds of
//! member accesses. The names the kept layout must not answer for are
//! checked too: an automatic variable of another type that shadows the
//! struct in a function, the same in a recursive call, a class property of
//! that name, and enums declared in procedural blocks whose constants share
//! a parameter's name. The functions' locals are laid out in each
//! activation, so the count is taken on rounds that do not call them. A
//! class property read through a receiver that makes the object (a call, in
//! a cast, a replication or a conditional) with no object alive before it
//! must still find the object.

fn run(src: &str) -> (Vec<String>, u64) {
    let sim = xezim::simulate(src, 100_000).expect("simulate failed");
    let lines = sim.output.iter().map(|o| o.message.clone());
    let lines = lines.filter(|l| l.starts_with("T|")).collect();
    (lines, sim.type_clone_rows())
}

/// `rounds` rounds of reads and writes of the members of a top-level packed
/// struct and of a class property of the same name; with `shadows`, each
/// round also calls the two functions whose automatic local shadows it.
fn members(rounds: usize, shadows: bool) -> String {
    let calls = if shadows {
        " + shadow(k) + rec(k % 4)"
    } else {
        ""
    };
    format!(
        r#"
typedef struct packed {{ logic [7:0] valid; logic [7:0][5:0] dest; }} sb_t;
typedef struct packed {{ logic [3:0] x; logic [11:0] y; }} other_t;
class holder;
  other_t sb;
  function void set(int k);
    sb.x = 4'(k);
    sb.y = 12'(k * 3);
  endfunction
endclass
module top;
  sb_t sb;
  logic [7:0] avail;
  int sum;
  holder h = new;
  function automatic int shadow(int k);
    other_t sb;
    sb.x = 4'(k);
    sb.y = 12'(k * 5);
    return sb.y + sb.x;
  endfunction
  function automatic int rec(int d);
    other_t sb;
    sb.y = 12'(d * 7);
    if (d > 0) sb.x = 4'(rec(d - 1));
    return sb.y ^ sb.x;
  endfunction
  initial #1 for (int k = 0; k < {rounds}; k++) begin
    avail = 8'(k * 37);
    for (int i = 0; i < 8; i++) sb.valid[i] = avail[i];
    sb.dest[k % 8] = 6'(k);
    sum += sb.dest[k % 8] + sb.valid{calls};
    h.set(k);
    sum += h.sb.y;
  end
  initial #2 $display("T|%0d %h %h", sum, sb, h.sb);
endmodule
"#
    )
}

#[test]
fn top_packed_members_are_laid_out_once() {
    let (lines, _) = run(&members(80, true));
    assert_eq!(lines, ["T|38808 6b3ce34c2ca248 f0ed"]);
    let (_, rows2) = run(&members(2, false));
    let (lines80, rows80) = run(&members(80, false));
    assert_eq!(lines80, ["T|21528 6b3ce34c2ca248 f0ed"]);
    let delta = rows80.saturating_sub(rows2);
    assert!(
        delta <= 200,
        "struct members copied grew by {delta} ({rows2} for 2 rounds, {rows80} for 80)"
    );
}

/// Enums declared in procedural blocks, whose constants share the name of
/// the parameter a top-level variable is sized with: inline, in a typedef,
/// and as a struct member (which declares its constants without a new
/// type). The top-level variable keeps its elaborated layout throughout.
const ENUMS: &str = r#"
module top;
  localparam int W = 4;
  typedef logic [W-1:0] el_t;
  logic [1:0][W-1:0] g;
  el_t [1:0] t;
  int k;
  initial begin
    k = 1;
    g = '1; g[k] = '0; g[k][0] = 1;
    t = '1; t[k] = '0; t[k][1] = 1;
    $display("T|0 %0d %b %b %b", $bits(g), g, g[k], t);
    begin : a
      enum {W = 4} e;
      logic [1:0][W-1:0] v;
      for (int i = 0; i < 3; i++) begin v = '1; v[k] = '0; v[k][0] = 1; end
      g = '1; g[k] = '0; g[k][1] = 1;
      $display("T|a %0d %b %b %b", $bits(v), v, v[k], g);
    end
    begin : b
      enum {W = 8} e;
      logic [1:0][W-1:0] v;
      for (int i = 0; i < 3; i++) begin v = '1; v[k] = '0; v[k][0] = 1; end
      t = '1; t[k] = '0; t[k][2] = 1;
      $display("T|b %0d %b %b %b", $bits(v), v, v[k], t);
    end
    begin : c
      struct packed { enum logic [3:0] {W = 8} e; logic [3:0] f; } s;
      s = '0;
      g = '1; g[k] = '0; g[k][2] = 1;
      $display("T|c %0d %b %b", $bits(g), g, g[k]);
    end
    begin : d
      typedef enum {W = 6} e_t;
      e_t e;
      logic [1:0][W-1:0] v;
      v = '1; v[k] = '0; v[k][0] = 1;
      t = '1; t[k] = '0; t[k][3] = 1;
      $display("T|d %0d %b %b %b", $bits(v), v, v[k], t);
    end
  end
endmodule
"#;

#[test]
fn procedural_enums_leave_top_packed_layouts_alone() {
    let (lines, _) = run(ENUMS);
    assert_eq!(
        lines,
        [
            "T|0 8 00011111 0001 00101111",
            "T|a 8 00011111 0001 00101111",
            "T|b 16 0000000111111111 00000001 01001111",
            "T|c 8 01001111 0100",
            "T|d 16 0000000111111111 00000001 10001111",
        ]
    );
}

const RECEIVERS: &str = r#"
class C;
  int v;
  function new(int x); v = x; endfunction
endclass
module top;
  function automatic C mk(int x);
    C c = new(x);
    return c;
  endfunction
  bit sel = 1;
  int r1, r2, r3, r4;
  initial begin
    r1 = C'(mk(5)).v;
    r2 = {1{mk(7)}}.v;
    r3 = (sel ? mk(9) : mk(1)).v;
    r4 = mk(11).v;
    $display("T|%0d %0d %0d %0d", r1, r2, r3, r4);
  end
endmodule
"#;

#[test]
fn receivers_that_make_their_object_find_it() {
    let (lines, _) = run(RECEIVERS);
    assert_eq!(lines, ["T|5 7 9 11"]);
}
