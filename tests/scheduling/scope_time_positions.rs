//! §3.14.2.3, §5.8, §20.3 (#1689): time literals and `$time`, `$stime` and
//! `$realtime` in a package, compilation-unit or class scope use that
//! scope's time unit in every statement and expression position, and so do
//! the initializers of the scope's variables, parameters and class
//! properties and the defaults of its subroutine arguments, whatever the
//! caller's unit. Expected lines are the reference simulator's.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000_000).expect("simulate");
    sim.output.iter().map(|line| line.message.clone()).collect()
}

fn expect(src: &str, want: &[&str]) {
    let got = lines(src);
    for w in want {
        assert!(
            got.iter().any(|l| l == w),
            "missing {w:?} in:\n{}",
            got.join("\n")
        );
    }
}

/// The issue: a `while` condition of a package task compared `$realtime` in the
/// caller's unit with a target in the package's.
#[test]
fn a_package_while_condition_reads_the_package_unit() {
    let src = r#"
`timescale 1ns/1ps
package timing;
  timeunit 1us / 1ns;
  task automatic run();
    realtime target = 5ns;
    realtime started = $realtime;
    int iterations = 0;
    while ($realtime < target) begin
      #1ns;
      iterations++;
    end
    $display("start=%g iterations=%0d end=%g", started, iterations, $realtime);
  endtask
endpackage

module top;
  timeunit 1ns / 1ps;
  initial begin
    #2;
    timing::run();
    $finish;
  end
endmodule
"#;
    expect(src, &["start=0.002 iterations=3 end=0.005"]);
}

/// `for` (initial value, condition, step), `while`, `do`-`while`, `repeat`
/// count, `wait`, `case` expression and items, `if`, assignment patterns,
/// replication, `?:`, a package variable initializer, an argument default and a
/// function return.
#[test]
fn every_statement_position_of_a_package_task_reads_the_package_unit() {
    let src = r#"
`timescale 1ns/1ps
package timing;
  timeunit 1us / 1ns;
  realtime pkg_var = 5ns;
  bit pkg_tick;
  parameter realtime PKG_P = 3ns;
  task automatic positions();
    int n;
    realtime r;
    time t;
    // for: init, condition, step
    n = 0;
    for (r = $realtime; r < 0.004; r = r + 1ns) n++;
    $display("for n=%0d r=%g", n, r);
    // while / do-while
    n = 0;
    while ($realtime < 4ns) begin #1ns; n++; end
    $display("while n=%0d now=%g", n, $realtime);
    n = 0;
    do begin #1ns; n++; end while ($realtime < 6ns);
    $display("do n=%0d now=%g", n, $realtime);
    // repeat count
    n = 0;
    repeat ($rtoi($realtime * 1000.0)) n++;
    $display("repeat n=%0d", n);
    // wait
    fork begin repeat (3) #1ns pkg_tick = ~pkg_tick; end join_none
    wait (pkg_tick && $realtime >= 7ns) $display("wait now=%g", $realtime);
    // case expression, items
    case ($time)
      0: $display("case zero");
      7: $display("case seven-us?");
      default: $display("case default t=%0d", $time);
    endcase
    case (1'b1)
      ($realtime > 6ns): $display("case item realtime>6ns");
      default: $display("case item default");
    endcase
    // if with time literal
    if ($realtime == 7ns) $display("if eq 7ns"); else $display("if ne 7ns %g", $realtime);
    // assignment pattern / replication / concatenation
    begin
      realtime arr[2];
      arr = '{$realtime, 2ns};
      $display("pattern %g %g", arr[0], arr[1]);
    end
    t = {2{$stime}} ;
    $display("repl %0d", t);
    // %t
    $display("sformatf %s", $sformatf("%0t", $time));
    // declarations
    $display("pkg_var=%g", pkg_var);
    // ternary and call args
    $display("cond %g", ($realtime > 1ns) ? $realtime : 0.0);
    $display("abs %g", $realtime + 0.0);
  endtask
  task automatic defaults(realtime d = 5ns);
    $display("default arg d=%g", d);
  endtask
  function automatic realtime now_f();
    return $realtime;
  endfunction
endpackage

module top;
  timeunit 1ns / 1ps;
  initial begin
    #2;
    timing::positions();
    timing::defaults();
    $display("func=%g", timing::now_f());
    $finish;
  end
endmodule
"#;
    expect(
        src,
        &[
            "for n=2 r=0.004",
            "while n=2 now=0.004",
            "do n=2 now=0.006",
            "repeat n=6",
            "wait now=0.007",
            "case zero",
            "case item realtime>6ns",
            "if eq 7ns",
            "pattern 0.007 0.002",
            "repl 0",
            "pkg_var=0.005",
            "cond 0.007",
            "abs 0.007",
            "default arg d=0.005",
            "func=0.007",
        ],
    );
}

/// A package parameter, localparam and variable initialized with time literals
/// hold them in the package's unit, read inside the package or from a module.
#[test]
fn package_declarations_are_in_the_package_unit() {
    let src = r#"
`timescale 1ns/1ps
package timing;
  timeunit 1us / 1ns;
  parameter realtime PKG_P = 3ns;
  localparam real PKG_R = 3ns;
  realtime pkg_v = 3ns;
  task automatic show();
    $display("pkg P=%g R=%g v=%g", PKG_P, PKG_R, pkg_v);
  endtask
endpackage
module m;
  timeunit 1us / 1ns;
  parameter realtime MP = 3ns;
  realtime mv = 3ns;
  initial $display("mod MP=%g mv=%g", MP, mv);
endmodule
module top;
  timeunit 1ns / 1ps;
  m u();
  initial begin
    #2;
    timing::show();
    $display("top sees P=%g R=%g v=%g", timing::PKG_P, timing::PKG_R, timing::pkg_v);
  end
endmodule
"#;
    expect(
        src,
        &[
            "mod MP=0.003 mv=0.003",
            "pkg P=0.003 R=0.003 v=0.003",
            "top sees P=0.003 R=0.003 v=0.003",
        ],
    );
}

/// Compilation-unit variables, parameters, argument defaults and subroutines; a
/// compilation-unit class (property, static property, `for` step, `repeat`); a
/// package class (parameter, property, argument default, `do`-`while`).
#[test]
fn compilation_unit_and_class_scopes_read_their_own_unit() {
    let src = r#"
`timescale 1us/1ns
// Compilation-unit scope: 1us / 1ns.
realtime cu_v = 5ns;
parameter realtime CU_P = 3ns;
task automatic cu_wait();
  int n = 0;
  while ($realtime < 0.005) begin #1ns; n++; end
  $display("cu while n=%0d now=%g", n, $realtime);
endtask
function automatic realtime cu_def(realtime d = 4ns);
  return d;
endfunction
class CuC;
  realtime limit = 6ns;
  static realtime slim = 2ns;
  task automatic run();
    int n = 0;
    for (realtime t = $realtime; t < limit; t += 1ns) n++;
    $display("cu class for n=%0d limit=%g slim=%g", n, limit, slim);
    n = 0;
    repeat ($rtoi(limit * 1000)) n++;
    $display("cu class repeat n=%0d", n);
  endtask
endclass
package p;
  timeunit 1us / 1ns;
  class PC #(parameter realtime PP = 7ns);
    realtime pv = 8ns;
    function realtime get(realtime x = 9ns);
      return x + pv + PP;
    endfunction
    task automatic waitfor();
      int n = 0;
      do begin #1ns; n++; end while ($realtime < pv);
      $display("pkg class do n=%0d now=%g", n, $realtime);
      case ($realtime) 0.009: $display("pkg class case 9ns"); default: $display("pkg class case default %g", $realtime); endcase
    endtask
  endclass
endpackage
`timescale 1ns/1ps
module top;
  initial begin
    CuC c = new;
    p::PC #() q = new;
    #2;
    $display("cu_v=%g CU_P=%g cu_def=%g", cu_v, CU_P, cu_def());
    cu_wait();
    c.run();
    $display("pkg class get=%g", q.get());
    q.waitfor();
    $finish;
  end
endmodule
"#;
    expect(
        src,
        &[
            "cu_v=0.005 CU_P=0.003 cu_def=0.004",
            "cu while n=3 now=0.005",
            "cu class for n=1 limit=0.006 slim=0.002",
            "cu class repeat n=6",
            "pkg class get=0.024",
            "pkg class do n=3 now=0.008",
            "pkg class case default 0.008",
        ],
    );
}

/// `$typename` and `$bits` do not evaluate their operand, so `$time` there
/// stays `time` (§20.6.1, §20.6.2); `%t` of a scoped `$time` in parentheses,
/// arithmetic or `?:` is displayed from the scope's unit (§20.4.3).
#[test]
fn a_scoped_time_read_keeps_its_type_and_its_display_unit() {
    let src = r#"
`timescale 1ns/1ps
package timing;
  timeunit 1us / 1ns;
  class C;
    task automatic go();
      #3us;
      $display("cls t=%0t paren=%0t sum=%0t cond=%0t", $time, ($time), $time + 64'd0, ($time > 0) ? $time : 64'd0);
      $display("cls typename %s %s bits=%0d", $typename($time), $typename($realtime), $bits($time));
    endtask
  endclass
  task automatic go();
    $display("pkg t=%0t paren=%0t", $time, ($time));
    $display("pkg typename %s", $typename($time));
    if ($typename($time) == "time") $display("pkg if typename ok");
  endtask
endpackage
module top;
  timeunit 1ns / 1ps;
  string tn;
  initial begin
    timing::C c = new;
    $timeformat(-9, 0, "", 0);
    tn = $typename($time);
    #2000;
    c.go();
    timing::go();
    $display("mod typename %s %s", $typename($time), tn);
  end
endmodule
"#;
    expect(
        src,
        &[
            "cls t=5000 paren=5000 sum=5000 cond=5000",
            "cls typename time real bits=64",
            "pkg t=5000 paren=5000",
            "pkg typename time",
            "pkg if typename ok",
            "mod typename time time",
        ],
    );
}
