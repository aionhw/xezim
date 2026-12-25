//! §13.5.2: a select or member write through a `ref` formal lands in the
//! caller's variable when that is an automatic one: a local of a task or a
//! method, or a variable of a procedural block. Only whole-variable writes did;
//! the others changed the callee's copy. The expected lines are Verilator's,
//! but for `unknown`: §11.5.1 discards a write at an x index.
use std::process::Command;

fn check(name: &str, design: &str, want: &[&str]) {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("ref_formal_local_select");
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join(format!("{name}.sv"));
    std::fs::write(&sv, design).unwrap();
    for env in [[("XEZIM_JIT", "0")], [("XEZIM_JIT", "1")], [("XEZIM_COMPILE_METHODS", "0")]] {
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--no-cache", "-s", "tb"])
            .arg(&sv)
            .envs(env)
            .env("XEZIM_JIT_EAGER", "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(got, want, "{env:?}\n{text}{}", String::from_utf8_lossy(&out.stderr));
    }
}

#[test]
fn every_select_shape_writes_the_callers_local() {
    check(
        "shapes",
        r#"
module tb;
  typedef struct packed { logic [3:0] hi; logic [1:0][3:0] lo; } ps_t;
  task automatic whole(ref logic [0:1][2:1][0:3] v); v = 16'h1234; $display("T|in whole %h", v); endtask
  task automatic bit1(ref logic [15:0] v); v[3] = 0; $display("T|in bit1 %h", v); endtask
  task automatic part1(ref logic [15:0] v); v[7:4] = 4'h2; $display("T|in part1 %h", v); endtask
  task automatic elem1(ref logic [0:1][2:1][0:3] v); v[1] = 8'h5a; $display("T|in elem1 %h", v); endtask
  task automatic elem2(ref logic [0:1][2:1][0:3] v); v[1][1] = 4'ha; $display("T|in elem2 %h", v); endtask
  task automatic elem3(ref logic [0:1][2:1][0:3] v); v[1][1][0:3] = 4'ha; $display("T|in elem3 %h", v); endtask
  task automatic bit3(ref logic [0:1][2:1][0:3] v); v[1][1][3] = 0; $display("T|in bit3 %h", v); endtask
  task automatic mem1(ref ps_t v); v.hi = 4'h3; $display("T|in mem1 %h", v); endtask
  task automatic mem2(ref ps_t v); v.lo[1] = 4'h3; $display("T|in mem2 %h", v); endtask
  task automatic mem3(ref ps_t v); v.lo[1][2:1] = 2'b00; $display("T|in mem3 %h", v); endtask
  function automatic void fpart(ref logic [0:1][2:1][0:3] v); v[1][1][0:3] = 4'ha; endfunction
  task automatic chain(ref logic [0:1][2:1][0:3] v); elem3(v); endtask
  task automatic conc(ref logic [0:1][2:1][0:3] v); {v[0][1], v[1][1]} = 8'h7b; $display("T|in conc %h", v); endtask
  task automatic inc(ref logic [0:1][2:1][0:3] v); v[1][1] += 4'h3; v[0][2]++; $display("T|in inc %h", v); endtask
  task automatic dyn(ref logic [0:1][2:1][0:3] v, input int i, j); v[i][j][1 +: 2] = 2'b00; $display("T|in dyn %h", v); endtask
  task automatic late(ref logic [0:1][2:1][0:3] v); #1; v[1][1][0:3] = 4'ha; #1 $display("T|in late %h", v); endtask
  task automatic work;
    logic [0:1][2:1][0:3] a; logic [15:0] b; ps_t s;
    a = '1; whole(a); $display("T|whole %h", a);
    b = '1; bit1(b); $display("T|bit1 %h", b);
    b = '1; part1(b); $display("T|part1 %h", b);
    a = '1; elem1(a); $display("T|elem1 %h", a);
    a = '1; elem2(a); $display("T|elem2 %h", a);
    a = '1; elem3(a); $display("T|elem3 %h", a);
    a = '1; bit3(a); $display("T|bit3 %h", a);
    s = '1; mem1(s); $display("T|mem1 %h", s);
    s = '1; mem2(s); $display("T|mem2 %h", s);
    s = '1; mem3(s); $display("T|mem3 %h", s);
    a = '1; fpart(a); $display("T|fpart %h", a);
    a = '1; chain(a); $display("T|chain %h", a);
    a = '1; conc(a); $display("T|conc %h", a);
    a = '1; inc(a); $display("T|inc %h", a);
    a = '1; dyn(a, 1, 2); $display("T|dyn %h", a);
    a = '1; late(a); $display("T|late %h", a);
  endtask
  initial work();
endmodule
"#,
        &[
            "T|in whole 1234",
            "T|whole 1234",
            "T|in bit1 fff7",
            "T|bit1 fff7",
            "T|in part1 ff2f",
            "T|part1 ff2f",
            "T|in elem1 ff5a",
            "T|elem1 ff5a",
            "T|in elem2 fffa",
            "T|elem2 fffa",
            "T|in elem3 fffa",
            "T|elem3 fffa",
            "T|in bit3 fffe",
            "T|bit3 fffe",
            "T|in mem1 3ff",
            "T|mem1 3ff",
            "T|in mem2 f3f",
            "T|mem2 f3f",
            "T|in mem3 f9f",
            "T|mem3 f9f",
            "T|fpart fffa",
            "T|in elem3 fffa",
            "T|chain fffa",
            "T|in conc f7fb",
            "T|conc f7fb",
            "T|in inc 0ff2",
            "T|inc 0ff2",
            "T|in dyn ff9f",
            "T|dyn ff9f",
            "T|in late fffa",
            "T|late fffa",
        ],
    );
}

/// Indices with side effects, another process that writes the variable while
/// the callee waits, strings, class handles, recursion, forks and methods.
#[test]
fn the_callee_and_the_caller_share_the_variable() {
    check(
        "shared",
        r#"
typedef struct packed { logic [3:0] hi; logic [1:0][3:0] lo; } ps_t;
class obj; int f; logic [7:0] g; int aa[string]; endclass
class k;
  function void clr(ref logic [15:0] v); v[7:4] = 0; endfunction
  task slow(ref logic [15:0] v); #1 v[0] = 0; endtask
  function void run(); logic [15:0] b = '1; clr(b); $display("T|method %h", b); endfunction
  task go(); logic [15:0] b = '1; slow(b); $display("T|method task %h", b); endtask
endclass
module tb;
  int calls = 0; logic [2:0] bad = 'x;
  function automatic int idx(int n); calls++; return n; endfunction
  function automatic int bump(ref logic [15:0] v); v[15:12] = 4'h7; return 1; endfunction
  task automatic once(ref logic [15:0] v); v[idx(4) +: 4] = 4'h0; v[bump(v)] = 0; v[17] = 0; $display("T|once in %h", v); endtask
  task automatic unknown(ref logic [15:0] v); v[bad] = 0; endtask
  task automatic seen(ref logic [15:0] v); #2 $display("T|seen %h %h %b", v, v[7:4], v[0]); v[11:8] = 4'h3; #2 $display("T|seen %h", v); endtask
  task automatic str(ref string s); s[1] = "X"; endtask
  task automatic two(ref bit [7:0] v); v[3:0] = 4'bx1z0; endtask
  task automatic handle(ref obj o); o.f = 5; o.g[3:0] = 4'h9; o.aa["key"] = 3; o = new; o.f = 6; endtask
  task automatic sgn(ref logic signed [7:0] v); v[7] = 1; $display("T|sgn in %0d %0d", v, v >>> 1); endtask
  task automatic rec(ref logic [15:0] v, input int n); v[n] = 0; if (n > 0) rec(v, n - 1); endtask
  task automatic same(ref logic [15:0] b); b[3:0] = 4'h5; $display("T|same in %h", b); endtask
  task automatic forked(ref logic [15:0] v); fork begin #1 v[3:0] = 4'h1; end begin #2 v[7:4] = 4'h2; end join $display("T|forked in %h", v); endtask
  task automatic waits(ref logic [15:0] v); fork begin wait (v[0] == 0); $display("T|wait %0t %h", $time, v); end begin #3 v[0] = 0; end join endtask
  task automatic work;
    logic [15:0] b; string s; bit [7:0] t; obj o, p; logic signed [7:0] g; k c; logic [3:0][7:0] pa; ps_t st;
    b = '1; once(b); $display("T|once %h %0d", b, calls);
    b = '1; unknown(b); $display("T|unknown %h", b);
    b = '1; fork seen(b); begin #1 b = 16'h0ab0; #2 b[3:0] = 4'hc; end join $display("T|seen out %h", b);
    s = "abc"; str(s); $display("T|str %s", s);
    t = '1; two(t); $display("T|two %h", t);
    o = new; p = o; handle(o); $display("T|handle %0d %h %0d %0d", p.f, p.g[3:0], p.aa["key"], o.f);
    g = 8'h10; sgn(g); $display("T|sgn %0d", g);
    b = '1; rec(b, 5); $display("T|rec %h", b);
    b = '1; same(b); $display("T|same %h", b);
    b = '1; forked(b); $display("T|forked %h", b);
    b = '1; waits(b); $display("T|waits %h", b);
    c = new; c.run(); c.go();
  endtask
  initial work();
endmodule
"#,
        &[
            "T|once in 7f0d",
            "T|once 7f0d 1",
            "T|unknown ffff",
            "T|seen 0ab0 b 0",
            "T|seen 03bc",
            "T|seen out 03bc",
            "T|str aXc",
            "T|two f4",
            "T|handle 5 9 3 6",
            "T|sgn in -112 -56",
            "T|sgn -112",
            "T|rec ffc0",
            "T|same in fff5",
            "T|same fff5",
            "T|forked in ff21",
            "T|forked ff21",
            "T|wait 9 fffe",
            "T|waits fffe",
            "T|method ff0f",
            "T|method task fffe",
        ],
    );
}
