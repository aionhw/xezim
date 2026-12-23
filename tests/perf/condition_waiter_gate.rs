//! §9.4.3 / §15.5.3: a parked `wait(cond)` is re-evaluated only when
//! something it reads may have changed. The `condition_waiter_rechecks`
//! profile counter counts each parked waiter a drain reschedules; the ceilings
//! keep idle waiters from being re-checked on every time step again. Expected
//! T| lines were recorded from the reference simulator.
use std::process::Command;

fn run(src: &str) -> (Vec<String>, u64) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_cond_gate_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_PROFILE_TIMING", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    let lines = text
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_string)
        .collect();
    let rechecks = text
        .lines()
        .find_map(|l| l.strip_prefix("[PROF] condition_waiter_rechecks="))
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or_else(|| panic!("missing condition_waiter_rechecks:\n{text}"));
    (lines, rechecks)
}

fn expected(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

/// Fifty idle `wait(done.triggered)` waiters over 200 time steps, next to
/// waiters that must still wake on a blocking trigger, a trigger through a
/// handle, a `&&` with a property, and a deferred (`->>`) trigger; a negated
/// `!done.triggered` is not gated and does not wake (no operand changes).
const TRIGGERED_DESIGN: &str = r#"
`timescale 1ns/1ns
class box;
  event e;
endclass
class watcher;
  event done;
  box b = new();
  int woke, woke_handle, woke_and;
  bit go;
  task automatic park();
    fork
      begin wait (done.triggered); woke++; end
    join_none
  endtask
  task automatic watch_all();
    fork
      begin wait (done.triggered); woke++; end
      begin wait (b.e.triggered); woke_handle++; end
      begin wait (go && done.triggered); woke_and++; end
    join_none
  endtask
endclass
module top;
  watcher idle[$];
  watcher w = new();
  event nba_ev;
  int nba_hits, neg_hits, steps;
  initial begin
    for (int i = 0; i < 50; i++) begin
      automatic watcher x = new();
      idle.push_back(x);
      x.park();
    end
    w.watch_all();
    fork
      begin wait (nba_ev.triggered); nba_hits++; end
    join_none
  end
  initial begin
    #5 -> w.done;
    $display("T|t=%0t blocking woke=%0d and=%0d", $time, w.woke, w.woke_and);
    #0 $display("T|t=%0t blocking delta woke=%0d and=%0d", $time, w.woke, w.woke_and);
    #5 -> w.b.e;
    #0 $display("T|t=%0t handle=%0d", $time, w.woke_handle);
    #5 ->> nba_ev;
    #0 $display("T|t=%0t nba before=%0d", $time, nba_hits);
    #1 $display("T|t=%0t nba after=%0d", $time, nba_hits);
    #9 w.go = 1; -> w.done;
    #0 $display("T|t=%0t and=%0d", $time, w.woke_and);
    -> w.done;
    fork
      begin wait (!w.done.triggered); neg_hits++; end
    join_none
    #0 $display("T|t=%0t neg same slot=%0d", $time, neg_hits);
    #1 $display("T|t=%0t neg next slot=%0d", $time, neg_hits);
  end
  initial begin
    for (steps = 0; steps < 200; steps++) #1;
    begin
      automatic int idle_woke = 0;
      foreach (idle[i]) idle_woke += idle[i].woke;
      $display("T|end steps=%0d idle_woke=%0d", steps, idle_woke);
    end
    $finish;
  end
endmodule
"#;

const TRIGGERED_EXPECTED: &str = "\
T|t=5 blocking woke=0 and=0
T|t=5 blocking delta woke=1 and=0
T|t=10 handle=1
T|t=15 nba before=0
T|t=16 nba after=1
T|t=25 and=1
T|t=25 neg same slot=0
T|t=26 neg next slot=0
T|end steps=200 idle_woke=0";

#[test]
fn triggered_waits_recheck_only_on_triggers() {
    let (lines, rechecks) = run(TRIGGERED_DESIGN);
    assert_eq!(lines, expected(TRIGGERED_EXPECTED));
    // Ungated, every idle waiter was re-checked on each drain (~30500).
    assert!(rechecks <= 1000, "condition_waiter_rechecks={rechecks}");
}

/// Fifty idle class waiters on a queue property, an int property and a
/// static queue, while a module loop writes block variables on every step.
const MODULE_WRITES_DESIGN: &str = r#"
`timescale 1ns/1ns
class watcher;
  int m_q[$];
  int count;
  static int sq[$];
  int woke_q, woke_count, woke_static;
  task automatic watch();
    fork
      begin wait (m_q.size() != 0); woke_q = $time; end
      begin wait (count == 3); woke_count = $time; end
      begin wait (sq.size() > 1); woke_static = $time; end
    join_none
  endtask
endclass
module top;
  watcher idle[$];
  watcher w = new();
  int steps;
  initial begin
    for (int i = 0; i < 50; i++) begin
      automatic watcher x = new();
      idle.push_back(x);
      x.watch();
    end
    w.watch();
  end
  initial begin
    longint acc;
    int last;
    acc = 0;
    for (steps = 0; steps < 200; steps++) begin
      acc += steps;
      last = steps;
      #1;
    end
    $display("T|end acc=%0d last=%0d", acc, last);
    $finish;
  end
  initial begin
    #20 w.m_q.push_back(7);
    #0 $display("T|t=%0t q=%0d", $time, w.woke_q);
    #10 w.count = 2;
    #10 w.count++;
    #0 $display("T|t=%0t count=%0d", $time, w.woke_count);
    #10 watcher::sq.push_back(1);
    #0 $display("T|t=%0t static one=%0d", $time, w.woke_static);
    #10 watcher::sq.push_back(2);
    #0 $display("T|t=%0t static two=%0d idle0=%0d", $time, w.woke_static, idle[0].woke_static);
  end
endmodule
"#;

const MODULE_WRITES_EXPECTED: &str = "\
T|t=20 q=20
T|t=40 count=40
T|t=50 static one=0
T|t=60 static two=60 idle0=60
T|end acc=19900 last=199";

#[test]
fn module_variable_writes_do_not_recheck_class_waiters() {
    let (lines, rechecks) = run(MODULE_WRITES_DESIGN);
    assert_eq!(lines, expected(MODULE_WRITES_EXPECTED));
    // Each module write noted every name: every idle waiter re-checked on
    // every step (~13500).
    assert!(rechecks <= 1500, "condition_waiter_rechecks={rechecks}");
}

/// Fifty idle waiters whose conditions compare against enum literals named
/// through a class (`item::CANCELLED`) and a package (`p::DONE`). A literal is
/// a constant, so it does not keep the wait ungated.
const ENUM_LITERAL_DESIGN: &str = r#"
`timescale 1ns/1ns
package p;
  typedef enum { IDLE, BUSY, DONE } state_e;
endpackage
class item;
  typedef enum { NEW, ACCEPTED, CANCELLED } status_e;
  status_e status;
  p::state_e st;
endclass
class watcher;
  bit is_reset;
  int woke;
  task automatic watch(item x);
    fork
      begin wait (is_reset == 1 || x.status == item::CANCELLED); woke = $time; end
      begin wait (x.st == p::DONE); woke += 1000; end
    join_none
  endtask
endclass
module top;
  watcher idle[$];
  watcher w = new(), r = new();
  item a = new(), b = new();
  int steps;
  initial begin
    for (int i = 0; i < 50; i++) begin
      automatic watcher x = new();
      automatic item t = new();
      idle.push_back(x);
      x.watch(t);
    end
    w.watch(a);
    r.watch(b);
  end
  initial begin
    longint acc;
    acc = 0;
    for (steps = 0; steps < 200; steps++) begin
      acc += steps;
      #1;
    end
    $display("T|end acc=%0d idle0=%0d", acc, idle[0].woke);
    $finish;
  end
  initial begin
    #20 a.status = item::ACCEPTED;
    #0 $display("T|t=%0t accepted=%0d", $time, w.woke);
    #10 a.status = item::CANCELLED;
    #0 $display("T|t=%0t cancelled=%0d", $time, w.woke);
    #10 r.is_reset = 1;
    #0 $display("T|t=%0t reset=%0d", $time, r.woke);
    #10 b.st = p::BUSY;
    #0 $display("T|t=%0t busy=%0d", $time, r.woke);
    #10 b.st = p::DONE;
    #0 $display("T|t=%0t done=%0d", $time, r.woke);
  end
endmodule
"#;

const ENUM_LITERAL_EXPECTED: &str = "\
T|t=20 accepted=0
T|t=30 cancelled=30
T|t=40 reset=40
T|t=50 busy=40
T|t=60 done=1040
T|end acc=19900 idle0=0";

#[test]
fn enum_literal_operands_do_not_ungate_waits() {
    let (lines, rechecks) = run(ENUM_LITERAL_DESIGN);
    assert_eq!(lines, expected(ENUM_LITERAL_EXPECTED));
    // A scoped literal left the wait ungated: every idle waiter was
    // re-checked on every drain (~61500).
    assert!(rechecks <= 1000, "condition_waiter_rechecks={rechecks}");
}

/// Fifty idle `wait(is_reset == 1)` waiters while a method taking a virtual
/// interface formal is called on every step. Binding and releasing the
/// formal writes no variable a parked wait reads.
const VIF_FORMAL_CALLS_DESIGN: &str = r#"
`timescale 1ns/1ns
interface bus_if;
  logic [7:0] data;
endinterface
class driver;
  bit is_reset;
  int woke;
  int sum;
  task automatic watch();
    fork
      begin wait (is_reset == 1); woke = $time; end
    join_none
  endtask
  function automatic int peek(virtual bus_if v, int k);
    return v.data + k;
  endfunction
endclass
module top;
  bus_if bif();
  driver idle[$];
  driver d = new();
  int steps;
  initial begin
    for (int i = 0; i < 50; i++) begin
      automatic driver x = new();
      idle.push_back(x);
      x.watch();
    end
    d.watch();
  end
  initial begin
    bif.data = 3;
    for (steps = 0; steps < 200; steps++) begin
      d.sum += d.peek(bif, steps);
      #1;
    end
    $display("T|end sum=%0d idle0=%0d d=%0d", d.sum, idle[0].woke, d.woke);
    $finish;
  end
  initial begin
    #50 d.is_reset = 1;
    #0 $display("T|t=%0t reset=%0d", $time, d.woke);
  end
endmodule
"#;

const VIF_FORMAL_CALLS_EXPECTED: &str = "\
T|t=50 reset=50
T|end sum=20500 idle0=0 d=50";

#[test]
fn virtual_interface_formals_do_not_recheck_waiters() {
    let (lines, rechecks) = run(VIF_FORMAL_CALLS_DESIGN);
    assert_eq!(lines, expected(VIF_FORMAL_CALLS_EXPECTED));
    // Each call's formal bind and release noted every name: every idle
    // waiter was re-checked twice per step (~10050).
    assert!(rechecks <= 1000, "condition_waiter_rechecks={rechecks}");
}

/// Fifty idle `wait(idle_sig == 1 && vif.idle_flag == 1)` waiters over 200
/// clock cycles, alongside active waiters on RTL signals, virtual-interface
/// signals, unpacked-array elements, and packed-struct fields. Output verified
/// byte-for-byte against reference simulator.
const SIGNAL_GATE_DESIGN: &str = r#"
`timescale 1ns/1ns
interface bus_if;
  logic ready;
  logic [7:0] data;
  logic idle_flag;
endinterface

class driver;
  virtual bus_if vif;
  int woke_vif;
  function new(virtual bus_if v);
    this.vif = v;
  endfunction
  task automatic watch();
    fork
      begin
        wait (vif.ready && vif.data == 8'hA5);
        woke_vif = $time;
      end
    join_none
  endtask
  task automatic watch_idle();
    fork
      begin
        wait (vif.idle_flag === 1'b1);
        woke_vif = -1;
      end
    join_none
  endtask
endclass

module top;
  logic clk = 0;
  logic rst_n = 0;
  logic idle_sig = 0;
  logic [7:0] cnt = 0;
  logic [7:0] mem [0:3];
  typedef struct packed { logic [3:0] a; logic [3:0] b; } pair_t;
  pair_t s = 0;
  bus_if bif();
  driver d;
  driver idle[$];
  int woke_rst = 0, woke_cnt = 0, woke_mem = 0, woke_struct = 0;

  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (rst_n) cnt <= cnt + 1;
  end

  initial begin
    bif.ready = 0;
    bif.data = 0;
    bif.idle_flag = 0;
    mem[0] = 0;
    mem[1] = 0;
    d = new(bif);
    for (int i = 0; i < 25; i++) begin
      automatic driver x = new(bif);
      idle.push_back(x);
      x.watch_idle();
      fork
        begin wait (idle_sig === 1'b1 && mem[1] == 8'hFF); end
      join_none
    end
    d.watch();
    fork
      begin wait (rst_n === 1'b1); woke_rst = $time; end
      begin wait (cnt == 8'd5); woke_cnt = $time; end
      begin wait (mem[0] == 8'h5A); woke_mem = $time; end
      begin wait (s.b == 4'h7); woke_struct = $time; end
    join_none

    #20 rst_n = 1;
    #0 $display("T|t=%0t rst=%0d", $time, woke_rst);
    repeat (10) @(posedge clk);
    $display("T|t=%0t cnt=%0d", $time, woke_cnt);
    #3 mem[0] = 8'h5A;
    #0 $display("T|t=%0t mem=%0d", $time, woke_mem);
    #2 s.b = 4'h7;
    #0 $display("T|t=%0t struct=%0d", $time, woke_struct);
    #1 bif.data = 8'hA5;
    #2 bif.ready = 1;
    #0 $display("T|t=%0t vif=%0d", $time, d.woke_vif);
    repeat (200) @(posedge clk);
    $display("T|end cnt=%0d idle0=%0d", cnt, idle[0].woke_vif);
    $finish;
  end
endmodule
"#;

const SIGNAL_GATE_EXPECTED: &str = "\
T|t=20 rst=20
T|t=115 cnt=65
T|t=118 mem=118
T|t=120 struct=120
T|t=123 vif=123
T|end cnt=209 idle0=0";

#[test]
fn signal_and_vif_waits_recheck_only_on_watched_signal_writes() {
    let (lines, rechecks) = run(SIGNAL_GATE_DESIGN);
    assert_eq!(lines, expected(SIGNAL_GATE_EXPECTED));
    // Ungated, the 50 idle waiters re-checked on every clock edge (>20,000).
    assert!(rechecks <= 1000, "condition_waiter_rechecks={rechecks}");
}

#[test]
fn signal_gated_waiters_stay_gated_across_checkpoint_restore() {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_cond_sig_ckpt_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let sv_path = dir.join("design.sv");
    let ckpt_path = dir.join("state.ckpt");
    std::fs::write(&sv_path, SIGNAL_GATE_DESIGN).expect("write design");
    let save_arg = format!("50ns,{}", ckpt_path.display());

    let run_with = |extra: &[&str]| -> (Vec<String>, u64) {
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--simulate", "-s", "top", sv_path.to_str().unwrap(), "--no-cache"])
            .args(extra)
            .env("XEZIM_PROFILE_TIMING", "1")
            .output()
            .expect("run xezim");
        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "simulation failed:\n{text}");
        let lines = text
            .lines()
            .filter(|l| l.starts_with("T|"))
            .map(str::to_string)
            .collect();
        let rechecks = text
            .lines()
            .find_map(|l| l.strip_prefix("[PROF] condition_waiter_rechecks="))
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or_else(|| panic!("missing condition_waiter_rechecks:\n{text}"));
        (lines, rechecks)
    };

    let (saved_lines, _) = run_with(&["--save-at", &save_arg]);
    assert_eq!(saved_lines, expected(SIGNAL_GATE_EXPECTED));
    let (restored_lines, restored_rechecks) = run_with(&["--restore", ckpt_path.to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(restored_lines, expected(SIGNAL_GATE_EXPECTED)[1..]);
    assert!(
        restored_rechecks <= 1000,
        "restored condition_waiter_rechecks={restored_rechecks}"
    );
}

/// §7.8, §7.9: waits on an associative-array property of the waiting object
/// or on a member of one of its struct elements, as a scoreboard that parks
/// one `wait (expected_alert[name].expected == 1 && cfg.under_reset == 0)` per
/// alert. The expected lines are Verilator 5.046's. Each waiter must still wake on its kind of write: an
/// element, `delete(key)` and `delete()`, another handle, a `ref` and an
/// `inout` argument, a method, a forked thread, `foreach`, a struct element
/// and a member, a reset release, and the scoreboard's loop of forever
/// threads.
const ASSOC_PROPERTY_DESIGN: &str = r#"
`timescale 1ns/1ns
typedef struct { bit expected; bit is_fatal; int max_delay; } exp_t;
class cfg_c;
  bit under_reset;
endclass
class sb;
  cfg_c cfg = new();
  int ia[int];
  int ka[int];
  int fa[int];
  exp_t ea[int];
  exp_t ma[int];
  exp_t sea[string];
  string names[$];
  function void bump(int k);
    ia[k]++;
  endfunction
  task automatic later(int k);
    fork
      begin #5 ia[k] = 1; end
    join_none
  endtask
  task automatic watch();
    fork
      begin wait (ia[1] == 1); $display("T|t=%0t element", $time); end
      begin wait (ia[4] == 0); $display("T|t=%0t delete_key", $time); end
      begin wait (ka[3] == 0); $display("T|t=%0t delete_all", $time); end
      begin wait (ia[7] == 1); $display("T|t=%0t other_handle", $time); end
      begin wait (ia[8] == 1); $display("T|t=%0t ref_arg", $time); end
      begin wait (ia[9] == 1); $display("T|t=%0t inout_arg", $time); end
      begin wait (ia[10] == 1); $display("T|t=%0t method", $time); end
      begin wait (ia[11] == 1); $display("T|t=%0t forked", $time); end
      begin wait (fa[7] == 2); $display("T|t=%0t foreach", $time); end
      begin wait (ea[3].expected == 1); $display("T|t=%0t struct_element", $time); end
      begin wait (ea[6].expected == 0); $display("T|t=%0t delete_struct_key", $time); end
      begin wait (ma[2].expected == 1 && cfg.under_reset == 0); $display("T|t=%0t struct_member", $time); end
      begin wait (ma[13].is_fatal == 1); $display("T|t=%0t foreach_member", $time); end
      begin wait (ma[14].expected == 1 && cfg.under_reset == 0); $display("T|t=%0t reset_release", $time); end
    join_none
    // The scoreboard shape: one forever thread per name, reading a loop-local automatic.
    foreach (names[i]) begin
      automatic string n = names[i];
      fork
        forever begin
          wait (sea[n].expected == 1 && cfg.under_reset == 0);
          $display("T|t=%0t loop %s max_delay=%0d", $time, n, sea[n].max_delay);
          sea[n].expected = 0;
        end
      join_none
    end
  endtask
endclass
task automatic set_ref(ref int a[int]);
  a[8] = 1;
endtask
function automatic void set_io(inout int a[int]);
  a[9] = 1;
endfunction
module top;
  sb s = new();
  sb o;
  logic clk = 0;
  initial forever #1 clk = ~clk;
  initial begin
    s.ia[4] = 7;
    s.ka[3] = 9;
    s.ka[4] = 9;
    s.fa[5] = 1; s.fa[6] = 1; s.fa[7] = 1;
    s.ea[6] = '{1, 0, 1};
    s.ma[2].max_delay = 0;
    s.ma[13].max_delay = 2;
    s.ma[14].max_delay = 4;
    for (int i = 0; i < 16; i++) begin
      s.names.push_back($sformatf("al%0d", i));
      s.sea[$sformatf("al%0d", i)] = '{0, 0, i};
    end
    s.watch();
    #10 s.ia[1] = 1;
    #10 s.ia.delete(4);
    #10 s.ka.delete();
    #10 o = s; o.ia[7] = 1;
    #10 set_ref(s.ia);
    #10 set_io(s.ia);
    #10 s.bump(10);
    #10 s.later(11);
    #10 foreach (s.fa[k]) s.fa[k] = 2;
    #10 s.ea[3] = '{1, 0, 3};
    #10 s.ea.delete(6);
    #10 s.ma[2].expected = 1;
    #10 foreach (s.ma[k]) s.ma[k].is_fatal = 1;
    #10 s.cfg.under_reset = 1;
    s.ma[14].expected = 1;
    #10 s.cfg.under_reset = 0;
    #10 s.sea[s.names[3]].expected = 1;
    #10 s.sea[s.names[9]] = '{1, 0, 99};
    #10 s.cfg.under_reset = 1;
    s.sea[s.names[12]].expected = 1;
    #10 s.cfg.under_reset = 0;
    #100 $display("T|end");
    $finish;
  end
endmodule
"#;

const ASSOC_PROPERTY_EXPECTED: &str = "\
T|t=10 element
T|t=20 delete_key
T|t=30 delete_all
T|t=40 other_handle
T|t=50 ref_arg
T|t=60 inout_arg
T|t=70 method
T|t=85 forked
T|t=90 foreach
T|t=100 struct_element
T|t=110 delete_struct_key
T|t=120 struct_member
T|t=130 foreach_member
T|t=150 reset_release
T|t=160 loop al3 max_delay=3
T|t=170 loop al9 max_delay=99
T|t=190 loop al12 max_delay=12
T|end";

#[test]
fn assoc_property_waits_recheck_only_on_writes() {
    let (lines, rechecks) = run(ASSOC_PROPERTY_DESIGN);
    assert_eq!(lines, expected(ASSOC_PROPERTY_EXPECTED));
    // Ungated, every waiter was re-checked at every time slot (17482).
    assert!(rechecks <= 1000, "condition_waiter_rechecks={rechecks}");
}

/// Waits on a member of a struct element of an associative-array property,
/// each woken by one kind of whole-struct write to the element: a variable,
/// a function result, a queue element, `foreach`, a method, a static
/// property, an `output` and an `inout` argument, a whole-array copy,
/// another handle, an element of another object, and an overwrite. Eight
/// waiters on an array nothing writes stay parked. The expected lines are
/// Verilator 5.046's.
const WHOLE_STRUCT_DESIGN: &str = r#"
`timescale 1ns/1ns
typedef struct { bit expected; bit is_fatal; int max_delay; } exp_t;
class sb;
  exp_t w1[int]; exp_t w2[int]; exp_t w3[int]; exp_t w4[int]; exp_t w5[int];
  exp_t w8[int]; exp_t w9[int]; exp_t w10[int]; exp_t w11[int]; exp_t w12[int];
  exp_t w14[int]; exp_t idle[int];
  static exp_t st[int];
  function exp_t mk(int d); exp_t t; t.expected = 1; t.is_fatal = 0; t.max_delay = d; return t; endfunction
  function void put5(int k, exp_t x); w5[k] = x; endfunction
  task automatic watch();
    fork
      begin wait (w1[6].expected == 1); $display("T|t=%0t var_copy", $time); end
      begin wait (w2[6].expected == 1); $display("T|t=%0t func_result", $time); end
      begin wait (w3[6].expected == 1); $display("T|t=%0t queue_elem", $time); end
      begin wait (w4[6].expected == 1); $display("T|t=%0t foreach_copy", $time); end
      begin wait (w5[6].expected == 1); $display("T|t=%0t method_copy", $time); end
      begin wait (st[6].expected == 1); $display("T|t=%0t static_copy", $time); end
      begin wait (w8[6].expected == 1); $display("T|t=%0t output_arg", $time); end
      begin wait (w9[6].expected == 1); $display("T|t=%0t array_copy", $time); end
      begin wait (w10[6].expected == 1); $display("T|t=%0t other_handle", $time); end
      begin wait (w11[6].expected == 1); $display("T|t=%0t elem_copy", $time); end
      begin wait (w12[6].expected == 1); $display("T|t=%0t inout_arg", $time); end
      begin wait (w14[6].expected == 1); $display("T|t=%0t overwrite", $time); end
    join_none
    for (int i = 0; i < 8; i++) begin
      automatic int k = i;
      fork wait (idle[k].expected == 1); join_none
    end
  endtask
endclass
module top;
  logic clk = 0;
  initial forever #1 clk = ~clk;
  sb s = new(); sb t; sb o = new(); exp_t v; exp_t q[$]; exp_t src[int];
  task automatic seto(output exp_t r); r.expected = 1; r.is_fatal = 0; r.max_delay = 8; endtask
  task automatic setio(inout exp_t r); r.expected = 1; endtask
  initial begin
    v.expected = 1; v.is_fatal = 0; v.max_delay = 7;
    q.push_back('{1, 0, 3}); src[6] = '{1, 0, 4};
    o.w11[6] = '{1, 0, 11};
    s.w14[6] = '{0, 0, 14};
    s.watch();
    #10 s.w1[6] = v;
    #10 s.w2[6] = s.mk(2);
    #10 s.w3[6] = q[0];
    #10 foreach (src[i]) s.w4[i] = src[i];
    #10 s.put5(6, v);
    #10 sb::st[6] = v;
    #10 seto(s.w8[6]);
    #10 s.w9 = src;
    #10 t = s; t.w10[6] = v;
    #10 s.w11[6] = o.w11[6];
    #10 setio(s.w12[6]);
    #10 s.w14[6] = v;
    #100 $display("T|end");
    $finish;
  end
endmodule
"#;

const WHOLE_STRUCT_EXPECTED: &str = "\
T|t=10 var_copy
T|t=20 func_result
T|t=30 queue_elem
T|t=40 foreach_copy
T|t=50 method_copy
T|t=60 static_copy
T|t=70 output_arg
T|t=80 array_copy
T|t=90 other_handle
T|t=100 elem_copy
T|t=110 inout_arg
T|t=120 overwrite
T|end";

#[test]
fn struct_element_waits_wake_on_whole_struct_writes() {
    let (lines, rechecks) = run(WHOLE_STRUCT_DESIGN);
    assert_eq!(lines, expected(WHOLE_STRUCT_EXPECTED));
    // Ungated, every waiter was re-checked at every time slot (7791).
    assert!(rechecks <= 1000, "condition_waiter_rechecks={rechecks}");
}

/// §13.5.2: a `ref` argument is the caller's variable, whatever property of
/// the object shares its name. A wait in a method on such an argument (an
/// associative, queue, dynamic, struct-element, fixed or scalar one, or one
/// a static property shares its name with) wakes on the caller's writes. The
/// gate watched the property instead, so these woke late or never. The
/// expected lines are Verilator 5.046's.
const REF_ARGUMENT_DESIGN: &str = r#"
typedef struct { bit e; int m; } s_t;
class sb;
  int cnt [int]; int q [$]; int fx [0:3]; int sc; int dy []; s_t ea [int]; static int st [int];
  task automatic r0(ref int zz [int]); wait (zz[1] == 1); $display("T|t=%0t other_name", $time); endtask
  task automatic r1(ref int cnt [int]); wait (cnt[1] == 1); $display("T|t=%0t assoc", $time); endtask
  task automatic r2(ref int q [$]); wait (q[0] == 1); $display("T|t=%0t queue_elem", $time); endtask
  task automatic r3(ref int dy []); wait (dy[1] == 1); $display("T|t=%0t dyn_elem", $time); endtask
  task automatic r4(ref s_t ea [int]); wait (ea[1].m == 1); $display("T|t=%0t struct_elem", $time); endtask
  task automatic r5(ref int cnt [int]); wait (cnt.num() == 2); $display("T|t=%0t num", $time); endtask
  task automatic r6(ref int cnt [int]); wait (cnt.exists(3)); $display("T|t=%0t exists", $time); endtask
  task automatic r7(ref int st [int]); wait (st[1] == 1); $display("T|t=%0t static_name", $time); endtask
  task automatic r8(ref int sc); wait (sc == 1); $display("T|t=%0t scalar", $time); endtask
  task automatic r9(ref int fx [0:3]); wait (fx[1] == 1); $display("T|t=%0t fixed", $time); endtask
endclass
module top;
  sb s; int oc [int], oq [$], od [], ost [int], osc, ofx [0:3], oz [int]; s_t oea [int];
  initial begin
    s = new; oq.push_back(0); od = new[2]; s.q.push_back(0); s.dy = new[2];
    fork s.r0(oz); s.r1(oc); s.r2(oq); s.r3(od); s.r4(oea); s.r5(oc); s.r6(oc); s.r7(ost); s.r8(osc); s.r9(ofx); join_none
    #10 oc[1] = 1; #1 oq[0] = 1; #1 od[1] = 1; #1 oea[1].m = 1; #1 oc[2] = 1; #1 oc[3] = 1;
    #1 ost[1] = 1; #1 osc = 1; #1 ofx[1] = 1; #1 oz[1] = 1;
    // the object's own properties of the same names wake none of them again
    #1 s.cnt[1] = 1; s.q[0] = 1; s.sc = 1; s.fx[1] = 1; sb::st[1] = 1;
    #5 $display("T|t=%0t end", $time);
    $finish;
  end
endmodule
"#;

const REF_ARGUMENT_EXPECTED: &str = "\
T|t=10 assoc
T|t=11 queue_elem
T|t=12 dyn_elem
T|t=13 struct_elem
T|t=14 num
T|t=15 exists
T|t=16 static_name
T|t=17 scalar
T|t=18 fixed
T|t=19 other_name
T|t=25 end";

#[test]
fn ref_argument_waits_wake_on_the_callers_writes() {
    let (lines, _) = run(REF_ARGUMENT_DESIGN);
    assert_eq!(lines, expected(REF_ARGUMENT_EXPECTED));
}

/// Fifty idle waiters, ten on each of five properties, while a method writes
/// 48 other properties on every step, as a UVM test bench does. The filter of
/// written names was 64 bits wide: with that many names in it most of the
/// idle waits matched by accident and were re-checked every step. Each waiter
/// must still wake on the one write of its own property.
const MANY_NAMES_DESIGN: &str = r#"
class busy;
  int w00_count, w01_addr, w02_data, w03_kind, w04_state, w05_len;
  int w06_mode, w07_mask, w08_head, w09_tail, w10_count, w11_addr;
  int w12_data, w13_kind, w14_state, w15_len, w16_mode, w17_mask;
  int w18_head, w19_tail, w20_count, w21_addr, w22_data, w23_kind;
  int w24_state, w25_len, w26_mode, w27_mask, w28_head, w29_tail;
  int w30_count, w31_addr, w32_data, w33_kind, w34_state, w35_len;
  int w36_mode, w37_mask, w38_head, w39_tail, w40_count, w41_addr;
  int w42_data, w43_kind, w44_state, w45_len, w46_mode, w47_mask;
  function void step(int n);
    w00_count = n; w01_addr = n; w02_data = n; w03_kind = n;
    w04_state = n; w05_len = n; w06_mode = n; w07_mask = n;
    w08_head = n; w09_tail = n; w10_count = n; w11_addr = n;
    w12_data = n; w13_kind = n; w14_state = n; w15_len = n;
    w16_mode = n; w17_mask = n; w18_head = n; w19_tail = n;
    w20_count = n; w21_addr = n; w22_data = n; w23_kind = n;
    w24_state = n; w25_len = n; w26_mode = n; w27_mask = n;
    w28_head = n; w29_tail = n; w30_count = n; w31_addr = n;
    w32_data = n; w33_kind = n; w34_state = n; w35_len = n;
    w36_mode = n; w37_mask = n; w38_head = n; w39_tail = n;
    w40_count = n; w41_addr = n; w42_data = n; w43_kind = n;
    w44_state = n; w45_len = n; w46_mode = n; w47_mask = n;
  endfunction
endclass

class idle;
  int stop_all, jump_forward, jump_back;
  bit phases_done;
  int pending[$];
  int woken;
  task park();
    fork
      begin wait (stop_all != 0); woken++; end
      begin wait (jump_forward || jump_back); woken++; end
      begin wait (jump_back == 3); woken++; end
      begin wait (phases_done == 1); woken++; end
      begin wait (pending.size() != 0); woken++; end
    join_none
  endtask
endclass

module top;
  busy b;
  idle w[10];
  int total;
  function automatic void show(string what);
    total = 0;
    foreach (w[i]) total += w[i].woken;
    $display("T|%s woken=%0d", what, total);
  endfunction
  initial begin
    b = new;
    foreach (w[i]) begin w[i] = new; w[i].park(); end
    for (int n = 1; n <= 400; n++) begin
      #1 b.step(n);
    end
    #1 show("idle");
    foreach (w[i]) w[i].stop_all = 1;
    #1 show("stop_all");
    foreach (w[i]) w[i].jump_back = 3;
    #1 show("jump_back");
    foreach (w[i]) w[i].phases_done = 1;
    #1 show("phases_done");
    foreach (w[i]) w[i].pending.push_back(i);
    #1 show("pending");
    $finish;
  end
endmodule
"#;

#[test]
fn many_written_names_do_not_recheck_idle_waiters() {
    let (lines, rechecks) = run(MANY_NAMES_DESIGN);
    assert_eq!(
        lines,
        expected(
            "\
T|idle woken=0
T|stop_all woken=10
T|jump_back woken=30
T|phases_done woken=40
T|pending woken=50"
        )
    );
    assert!(rechecks <= 2000, "condition_waiter_rechecks={rechecks}");
}
