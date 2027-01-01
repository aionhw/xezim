//! §9.4.3: a `wait` on a clocking input (§14.13) or on a queue or dynamic array
//! of the waiting subroutine (§7.5, §7.10) is evaluated again when the sample or
//! the collection has been written, not at every scheduling pass, and still
//! resumes at the same point of the time step. Each design runs with the gate,
//! without it (`XEZIM_COND_GATE=0`), and with a check of every evaluation that
//! the gate saves (`2`). The expected lines follow §9.4.3 and §14.13; where §4.7
//! leaves an order inside one time step open, they keep the one without the gate.
use std::process::Command;

struct Outcome {
    lines: Vec<String>,
    text: String,
}

impl Outcome {
    /// The value of the profile line `[PROF] <name>=<value>`.
    fn count(&self, name: &str) -> u64 {
        let prefix = format!("[PROF] {name}=");
        self.text
            .lines()
            .find_map(|l| l.strip_prefix(prefix.as_str()))
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or_else(|| panic!("missing {name}:\n{}", self.text))
    }
}

fn scratch() -> std::path::PathBuf {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_parked_wait_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    dir
}

/// Run `design.sv` in `dir`; `gate` is the value of `XEZIM_COND_GATE`.
fn run_in(dir: &std::path::Path, gate: &str, extra: &[&str]) -> Outcome {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", "design.sv", "--no-cache"])
        .args(extra)
        .current_dir(dir)
        .env("XEZIM_PROFILE_TIMING", "1")
        .env("XEZIM_COND_GATE", gate)
        .output()
        .expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(
        out.status.success(),
        "simulation failed (gate {gate}):\n{text}"
    );
    let lines = text
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_string)
        .collect();
    Outcome { lines, text }
}

/// How often a parked condition was evaluated.
fn evaluations(out: &Outcome) -> u64 {
    out.count("condition_waiter_rechecks") + out.count("condition_waiter_checks")
}

fn expected(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

/// `src` prints `lines` with the gate, without it and with its check; the
/// result is the number of evaluations with and without it.
fn resumes_as_if_polled(src: &str, lines: &str) -> (u64, u64) {
    let dir = scratch();
    std::fs::write(dir.join("design.sv"), src).expect("write design");
    let [polled, gated, checked] = ["0", "1", "2"].map(|gate| run_in(&dir, gate, &[]));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(polled.lines, expected(lines), "polled");
    assert_eq!(gated.lines, expected(lines), "gated");
    assert_eq!(checked.lines, expected(lines), "checked");
    (evaluations(&gated), evaluations(&polled))
}

const SAMPLES: &str = r#"
`timescale 1ns/1ns
typedef struct packed { logic p; logic n; logic [1:0] v; } pair_t;
interface bus_if(input logic clk);
  pair_t s = 0;
  logic one = 0;
  logic [3:0] data = 0, late = 0, now = 0;
  logic [3:0] drive = 0;
  wire [3:0] io = drive;
  logic [3:0] o;
  clocking cb @(posedge clk);
    default input #1step output #1;
    input s, one, data;
    input #2 late;
    input #0 now;
    inout io;
    output o;
  endclocking
endinterface
class cfg_t;
  virtual bus_if vif;
  bit stop;
  int want = 5;
endclass
class agent;
  cfg_t cfg;
  virtual bus_if other;
  mailbox #(int) box = new;
  semaphore key = new(0);
  event ev;
  task automatic say(string what); $display("T|%0t %s", $time, what); endtask

  // A sample changes at the clocking event only, by the input's skew.
  task automatic samples();
    fork
      begin wait (cfg.vif.cb.data == 3); say("data 3"); wait (cfg.vif.cb.data != 3); say("data not 3"); end
      begin wait (cfg.vif.cb.late == 3); say("late 3"); wait (cfg.vif.cb.late != 3); say("late not 3"); end
      begin wait (cfg.vif.cb.now == 3); say("now 3"); wait (cfg.vif.cb.now != 3); say("now not 3"); end
      begin wait (cfg.vif.cb.data[1]); say("data[1]"); wait (cfg.vif.cb.data[3:2] == 2); say("data[3:2]"); end
      begin wait (cfg.vif.data == 9); say("raw data 9"); end
      begin wait (cfg.vif.cb.data == 9); say("sampled data 9"); end   // never: gone before the edge
    join_none
    #1 cfg.vif.data = 9;                       // 1: raw, back before the edge
    #1 cfg.vif.data = 0;                       // 2
    @(posedge cfg.vif.clk);                    // 5
    cfg.vif.data <= 3; cfg.vif.late <= 3; cfg.vif.now <= 3;      // seen at the edge at 15, now at 5
    @(posedge cfg.vif.clk);                    // 15
    #9 cfg.vif.data = 8; cfg.vif.late = 8; cfg.vif.now = 8;      // 24: too late for #2
    #30 disable fork;
  endtask

  // A sample next to a property, a local, a raw signal, a mailbox, an event.
  task automatic mixed();
    logic old = cfg.vif.cb.s.p;
    int n = 0;
    fork
      begin wait (cfg.vif.cb.s.p != old && !cfg.stop); say("p changed"); old = cfg.vif.cb.s.p;
            wait (cfg.vif.cb.s.p != old && !cfg.stop); say("p changed again"); end
      begin wait (cfg.vif.cb.s.p != cfg.vif.cb.s.n); say("p != n"); end
      begin wait (cfg.vif.cb.s == 4'b1010); say("whole sample"); end
      begin wait (cfg.vif.cb.s.v == n); say("v == n"); wait (cfg.vif.cb.s.v == n + 1); say("v == n + 1"); end
      begin wait (cfg.vif.cb.data == cfg.want); say("data == want"); end
      begin wait (cfg.vif.cb.one && box.num() > 0); say("one and a message"); end
      begin wait (cfg.vif.cb.one && ev.triggered); say("one and the event"); end
      begin key.get(1); wait (cfg.vif.cb.one); say("one and the key"); end
      begin wait (cfg.vif.cb.one != cfg.vif.one); say("one differs from its sample"); end
    join_none
    @(posedge cfg.vif.clk); cfg.vif.s.p <= 1; cfg.stop = 1;
    @(posedge cfg.vif.clk); cfg.vif.s.v <= 2; n = 1;
    #2 cfg.stop = 0;
    @(posedge cfg.vif.clk); cfg.vif.s.p <= 0; cfg.want = 8;
    #3 n = 0;
    @(posedge cfg.vif.clk); cfg.vif.s <= 4'b1010; cfg.vif.one <= 1; -> ev;
    @(posedge cfg.vif.clk); key.put(1);
    #4 box.put(1);
    @(posedge cfg.vif.clk); #1 -> ev;
    #20 disable fork;
  endtask

  // The handles on the way to the sample point somewhere else meanwhile.
  task automatic moved();
    virtual bus_if mine = cfg.vif;
    cfg_t kept = cfg;
    cfg_t fresh = new;
    @(posedge cfg.vif.clk); cfg.vif.data = 1; other.data = 6;
    @(posedge cfg.vif.clk);
    fork
      begin wait (cfg.vif.cb.data == 6); say("moved to 6"); wait (cfg.vif.cb.data == 1); say("back to 1"); end
      begin wait (cfg.vif.cb.data == 7); say("moved to 7"); end
    join_none
    #1 cfg.vif = other;                        // holds 6 already
    #1 cfg.vif = mine;                         // holds 1
    @(posedge mine.clk); other.data = 7;
    @(posedge mine.clk); #2;
    fresh.vif = other; cfg = fresh;            // another object: holds 7
    #1 cfg = kept;
    #20 disable fork;
  endtask

  // An inout has a sample; an output is what the block drives.
  task automatic driven();
    fork
      begin wait (cfg.vif.cb.io == 4); say("io 4"); end
      begin wait (cfg.vif.o == 6); say("o 6"); end
    join_none
    @(cfg.vif.cb); cfg.vif.cb.o <= 6; cfg.vif.drive <= 4;
    @(cfg.vif.cb);
    #20 disable fork;
  endtask
endclass
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  bus_if bus(clk), spare(clk);
  agent a = new;
  initial begin
    a.cfg = new; a.cfg.vif = bus; a.other = spare;
    a.samples();
    $display("T|%0t --", $time); a.mixed();
    $display("T|%0t --", $time); a.moved();
    $display("T|%0t --", $time); a.driven();
    $display("T|%0t end", $time);
    $finish;
  end
endmodule
"#;

const SAMPLES_LINES: &str = r#"T|1 raw data 9
T|5 now 3
T|15 data 3
T|15 late 3
T|15 data[1]
T|25 data not 3
T|25 now not 3
T|25 data[3:2]
T|35 late not 3
T|54 --
T|54 v == n
T|65 p != n
T|67 p changed
T|75 data == want
T|75 whole sample
T|75 v == n + 1
T|85 p changed again
T|85 one differs from its sample
T|95 one and the key
T|99 one and a message
T|106 one and the event
T|126 --
T|146 moved to 6
T|147 back to 1
T|167 moved to 7
T|188 --
T|196 o 6
T|205 io 4
T|225 end"#;

/// §14.13, §14.4: a sample changes at the clocking event, by the skew of its
/// input, next to other operands, and through handles that move meanwhile.
#[test]
fn a_wait_on_a_sample_resumes_with_the_sample() {
    resumes_as_if_polled(SAMPLES, SAMPLES_LINES);
}

const ONE_STEP: &str = r#"
`timescale 1ns/1ns
// Several clocking events in one time step, and the order of what runs there.
interface bus_if(input logic clk);
  logic [3:0] data = 0;
  int nba = 0;
  clocking cb @(posedge clk);
    default input #0;
    input data;
  endclocking
endinterface
class agent;
  virtual bus_if vif;
  int q[$];
  task automatic say(string what); $display("T|%0t %s nba=%0d", $time, what, vif.nba); endtask
  task automatic watch();
    int mine[$];
    fork
      forever begin @(vif.cb); say("event"); #1; end
      for (int i = 1; i < 6; i++) begin wait (vif.cb.data == i); say($sformatf("sample %0d", i)); end
      forever begin wait (mine.size() > 0); say($sformatf("mine %0d", mine.pop_front())); end
      forever begin wait (q.size() > 0); say($sformatf("shared %0d", q.pop_front())); end
      forever begin @(posedge vif.clk); mine.push_back(1); q.push_back(1); vif.nba <= vif.nba + 1; end
      forever begin @(negedge vif.clk); mine.push_back(2); #0 mine.push_back(3); vif.nba <= vif.nba + 1; mine.push_back(4); end
    join_none
  endtask
endclass
module top;
  logic clk = 0;
  bus_if bus(clk);
  agent a = new;
  initial begin
    a.vif = bus;
    a.watch();
    #5 bus.data = 1; clk = 1;
    #5 clk = 0;
    #5 bus.data = 2; clk = 1; #0 clk = 0; #0 bus.data = 3; #0 clk = 1;
    #5 clk = 0;
    #5 clk = 1; bus.data = 4;
    #5 clk = 0; #0 clk = 1; #0 bus.data = 5; #0 clk = 0;
    #5 clk <= 1;
    #5 $display("T|%0t end", $time);
    $finish;
  end
endmodule
"#;

const ONE_STEP_LINES: &str = r#"T|5 mine 1 nba=0
T|5 shared 1 nba=0
T|5 sample 1 nba=1
T|5 event nba=1
T|10 mine 2 nba=1
T|10 mine 3 nba=1
T|10 mine 4 nba=1
T|15 mine 1 nba=2
T|15 shared 1 nba=2
T|15 mine 2 nba=2
T|15 mine 3 nba=2
T|15 mine 4 nba=2
T|15 mine 1 nba=2
T|15 shared 1 nba=2
T|15 event nba=3
T|20 mine 2 nba=3
T|20 mine 3 nba=3
T|20 mine 4 nba=3
T|25 mine 1 nba=4
T|25 shared 1 nba=4
T|25 event nba=5
T|30 mine 2 nba=5
T|30 mine 1 nba=5
T|30 mine 3 nba=5
T|30 mine 4 nba=5
T|30 shared 1 nba=5
T|30 mine 2 nba=5
T|30 mine 3 nba=6
T|30 mine 4 nba=6
T|30 event nba=6
T|35 mine 1 nba=6
T|35 shared 1 nba=6
T|35 event nba=7
T|40 end"#;

const LATE: &str = r#"
`timescale 1ns/1ns
class agent;
  task automatic run();
    int q[$];
    fork
      begin wait (q.size() > 0); $display("T|%0t written", $time); end
      begin wait (top.second); $display("T|%0t second", $time); q.push_back(1); end
      begin wait (top.first); $display("T|%0t first", $time); -> top.e; end
    join
  endtask
endclass
module top;
  event e;
  logic first = 0, second = 0;
  always @(e) second = 1;
  initial begin
    agent a;
    a = new;
    fork a.run(); join_none
    #5 first <= 1;
    repeat (3) #5;
    $display("T|%0t end", $time);
    $finish;
  end
endmodule
"#;

/// §4.4, §15.5.1: an event that a resumed process triggers after the
/// nonblocking assignments wakes its processes in the same time step, and so
/// does what they write in turn, also when the only other wait is gated.
#[test]
fn what_a_resumed_process_does_is_seen_at_once() {
    resumes_as_if_polled(LATE, "T|5 first\nT|5 second\nT|5 written\nT|20 end");
}

const TURNS: &str = r#"
`timescale 1ns/1ns
// In each task a process ahead in the queue makes a condition true, then
// toggles `s`. A wait whose turn comes next resumes before `always @(s)`.
interface bus_if(input logic clk);
  logic [1:0] d = 0;
  clocking cb @(clk); input d; endclocking
endinterface
class agent;
  virtual bus_if vif;
  int m_q[$];
  function automatic void fill(input int v, output int x[$]); x = '{v, v}; endfunction
  function automatic void put(ref int x[$], input int v); x.push_back(v); endfunction
  function automatic void put_last(ref int y[$], input int v); put(y, v); endfunction
  // Written by a fork child that starts after the join_any.
  task automatic child(string id);
    int q[$];
    fork
      begin wait (top.on && q.size() > 0); $display("T|%0t %s child", $time, id); end
      begin @(vif.cb); fork #0; q.push_back(1); join_any top.s = ~top.s; end
    join
  endtask
  // Written by methods, through an output and a ref argument and a property.
  task automatic method(string id);
    int q[$], r[$], p[$];
    fork
      begin wait (q.size() > 0); $display("T|%0t %s output", $time, id); end
      begin wait (r.size() > 0); $display("T|%0t %s ref", $time, id); end
      begin wait (p.size() > 0 && p[0] == 3); $display("T|%0t %s property", $time, id); end
      begin @(vif.cb); fork #0; begin fill(1, q); put_last(r, 2); m_q = '{3}; p = m_q; end join_any top.s = ~top.s; end
    join
  endtask
  // Released by a nonblocking assignment: the first process writes what the
  // second waits for, and the third waits for the assignment as well.
  task automatic nonblocking(string id);
    int q[$];
    fork
      begin wait (top.en); q.push_back(1); top.s = ~top.s; end
      begin wait (q.size() > 0); $display("T|%0t %s after en", $time, id); end
      begin wait (top.en && q.size() == 1); $display("T|%0t %s with en", $time, id); end
      begin wait (vif.cb.d == 2 && q.size() == 1); $display("T|%0t %s sample", $time, id); end
      begin @(vif.cb); vif.d <= 2; #1 top.en <= 1; end
    join
  endtask
  // Released by a wait that is polled at every pass: `ev.triggered` is no
  // variable that a write could wake it on.
  task automatic polled(string id);
    int q[$];
    fork
      begin wait (top.ev.triggered && top.on); q.push_back(1); $display("T|%0t %s polled", $time, id); end
      begin wait (q.size() > 0); $display("T|%0t %s after polled", $time, id); end
    join
  endtask
  // The first of two waits on one queue empties it again.
  task automatic taken(string id);
    int q[$];
    fork
      begin wait (q.size() > 0); $display("T|%0t %s first %0d", $time, id, q[0]); q.delete(); top.s = ~top.s; end
      begin wait (q.size() > 0); $display("T|%0t %s second %0d", $time, id, q[0]); q.delete(); end
      begin @(vif.cb); fork #0; q.push_back(4); join_any top.s = ~top.s; #2 q.push_back(5); end
    join
  endtask
  // True for a part of the time step only.
  task automatic brief(string id);
    int q[$];
    fork
      begin @(top.t); fork top.s = ~top.s; q = '{3, 1}; join wait (top.on); q.delete(); end
      begin wait (q.size() > 0 && q[0] == 3); $display("T|%0t %s brief", $time, id); end
    join_none
    @(vif.cb); #1 disable fork;
  endtask
endclass
module top;
  logic clk = 0, on = 1, en = 0, s = 0, t = 0;
  event ev;
  bus_if bus(clk);
  always @(s) $display("T|%0t s=%0d", $time, s);
  always @(posedge clk) t <= ~t;
  agent a = new;
  initial begin
    a.vif = bus;
    #1;
    fork #4 clk = 1; a.child("A"); a.child("B"); join
    fork #5 clk = 0; a.method("A"); a.method("B"); join
    fork begin #5 clk = 1; #5 clk = 0; end a.nonblocking("A"); a.nonblocking("B"); join
    fork #5 clk = 1; a.taken("A"); a.taken("B"); join
    clk = 0;
    fork #3 -> ev; a.polled("A"); a.polled("B"); join
    fork #5 clk = 1; a.brief("A"); a.brief("B"); join
    $display("T|%0t end", $time);
    $finish;
  end
endmodule
"#;

const TURNS_LINES: &str = r#"T|5 A child
T|5 B child
T|5 s=1
T|5 s=0
T|10 A output
T|10 A ref
T|10 A property
T|10 B output
T|10 B ref
T|10 B property
T|10 s=1
T|10 s=0
T|16 s=1
T|16 s=0
T|16 A after en
T|16 A with en
T|16 B after en
T|16 B with en
T|20 A sample
T|20 B sample
T|25 A first 4
T|25 s=1
T|25 B first 4
T|25 s=0
T|25 s=1
T|25 s=0
T|27 A second 5
T|27 B second 5
T|30 A polled
T|30 A after polled
T|30 B polled
T|30 B after polled
T|35 s=1
T|35 s=0
T|35 A brief
T|35 B brief
T|36 end"#;

/// §4.4.2.2: a wait is evaluated when its turn comes, after the processes
/// queued before it. It resumes ahead of what they wake, and on a value that
/// a later process of the same time step takes away again.
#[test]
fn a_wait_sees_what_ran_before_its_turn() {
    resumes_as_if_polled(TURNS, TURNS_LINES);
}

const STAGES: &str = r#"
`timescale 1ns/1ns
// Each stage wakes the next one in a later pass of the same time step. The
// last one writes the queue.
class agent;
  task automatic run(int n);
    int q[$];
    fork
      begin wait (q.size() > 0); $display("T|%0t %0d written", $time, n); end
      begin wait (top.b[n]); $display("T|%0t %0d second", $time, n); q.push_back(1); end
      for (int i = 0; i < n; i++) begin wait (top.b[i]); -> top.e[i]; end
    join
  endtask
endclass
module top;
  event e[8];
  logic [8:0] b = 0;
  for (genvar i = 0; i < 8; i++) always @(e[i]) b[i+1] = 1;
  agent a = new;
  initial begin
    for (int n = 1; n < 8; n++) begin
      fork a.run(n); join_none
      #5 b[0] <= 1;
      #5 b = 0;
      #5 $display("T|%0t end", $time);
    end
    $finish;
  end
endmodule
"#;

const STAGES_LINES: &str = r#"T|5 1 second
T|5 1 written
T|15 end
T|20 2 second
T|20 2 written
T|30 end
T|35 3 second
T|35 3 written
T|45 end
T|50 4 second
T|50 4 written
T|60 end
T|65 5 second
T|65 5 written
T|75 end
T|80 6 second
T|80 6 written
T|90 end
T|95 7 second
T|95 7 written
T|105 end"#;

/// §9.4.3: a write in the last pass of a time step still ends the wait.
#[test]
fn a_write_in_a_late_pass_ends_the_wait() {
    resumes_as_if_polled(STAGES, STAGES_LINES);
}

const COPIES: &str = r#"
`timescale 1ns/1ns
function automatic int total(int x[$]); total = 0; foreach (x[i]) total += x[i]; endfunction
class agent;
  task automatic sums();
    int q[$];
    fork
      begin wait (total(q) > 4); $display("T|%0t sum", $time); end
      begin #1 q.push_back(3); #6 q.push_back(3); end
    join
  endtask
  task automatic counts();
    int q[$];
    int n = 0;
    fork
      begin wait (q.size() > 0 && n == 3); $display("T|%0t count", $time); end
      begin #2 q.push_back(1); #6 n = 3; end
    join
  endtask
endclass
module top;
  initial begin
    agent a;
    a = new;
    fork a.counts(); a.sums(); join
    $finish;
  end
endmodule
"#;

/// §13.5.1: a condition that passes a queue by value writes the formal. That
/// ends no wait, so the two aren't evaluated in turn without end.
#[test]
fn a_condition_that_copies_a_queue_wakes_no_wait() {
    let (gated, polled) = resumes_as_if_polled(COPIES, "T|7 sum\nT|8 count");
    assert!(
        gated <= polled && polled < 100,
        "gated {gated}, polled {polled}"
    );
}

/// §4.4: several clocking events in one time step, and what runs before and
/// after the nonblocking assignments of each pass.
#[test]
fn waits_keep_their_place_in_a_time_step() {
    resumes_as_if_polled(ONE_STEP, ONE_STEP_LINES);
}

const WRITES: &str = r#"
`timescale 1ns/1ns
package p;
  typedef int int_q[$];
  typedef int int_d[];
  typedef struct { int a; int b; } rec_t;
  class box; int v; endclass
  class writer;
    int_q kept = '{1, 5};
    string five = "five";
    mailbox #(int) box_of = new;
    semaphore key = new(0);
    event ev;
    int late = 9;
    task automatic say(string form, int k, int n);
      $display("T|%0t %s %0d: %0d", $time, form, k, n);
    endtask
    function automatic void push(ref int x[$], input int v); x.push_back(v); endfunction
    function automatic void push_far(ref int y[$], input int v); push(y, v); endfunction
    function automatic void fill(output int x[$], input int v); x = '{v}; endfunction
    function automatic void set0(ref int x[$], input int v); x[0] = v; endfunction
    function automatic void set0_far(ref int y[$], input int v); set0(y, v); endfunction
    function automatic void clear(ref int x[$]); x.delete(); endfunction
    function automatic void grow(ref int x[], input int n); x = new[n]; endfunction
    function automatic void fill_d(output int x[], input int n); x = new[n]; endfunction
    function automatic int_q make(int v); make = '{v}; endfunction
    task automatic later(ref int x[$], input int v); #1 x.push_back(v); endtask

    // All forms at once: every activation has a queue of its own.
    task automatic all();
      for (int i = 0; i < 16; i++) fork automatic int k = i; first(k); join_none
      wait fork;
      for (int i = 0; i < 12; i++) fork automatic int k = i; element(k); join_none
      wait fork;
      for (int i = 0; i < 8; i++) fork automatic int k = i; empty(k); join_none
      wait fork;
      for (int i = 0; i < 10; i++) fork automatic int k = i; dynamic(k); join_none
      wait fork;
      for (int i = 0; i < 3; i++) begin members(i); table_of(i); mixed(i); kept_queue(i); end
    endtask
    // Every way to give an empty queue its first element.
    task automatic first(int k);
      int q[$];
      fork begin wait (q.size() > 0); say("first", k, q[0]); end join_none
      #(k + 1);
      case (k)
        0: q.push_back(5);
        1: q.push_front(5);
        2: q.insert(0, 5);
        3: q = '{5};
        4: q = kept;
        5: q = {q, 32'd5};
        6: push(q, 5);
        7: push_far(q, 5);
        8: fill(q, 5);
        9: q = make(5);
        10: {>>{q}} = {32'd5, 32'd6};
        11: fork q.push_back(5); join
        12: fork begin #1 q.push_back(5); end join_none
        13: later(q, 5);
        14: q[0] = 5;
        default: begin q.push_back(4); q[$] = 5; end
      endcase
      #40;
    endtask
    // Every way to change an element.
    task automatic element(int k);
      int q[$] = '{1, 2};
      fork begin wait (q[0] == 5); say("element", k, q.size()); end join_none
      #(k + 1);
      case (k)
        0: q[0] = 5;
        1: foreach (q[i]) q[i] = 5;
        2: set0(q, 5);
        3: set0_far(q, 5);
        4: q = '{5, 6};
        5: begin q[1] = 5; void'(q.pop_front()); end
        6: begin q[1] = 5; q.reverse(); end
        7: begin q[1] = 5; q.rsort(); end
        8: begin q[1] = 5; q.delete(0); end
        9: q[0] += 4;
        10: q[0][2] = 1;
        default: begin q = kept; q = q[1:$]; end
      endcase
      #40;
    endtask
    // Every way to empty a queue.
    task automatic empty(int k);
      int q[$] = '{7};
      fork begin wait (q.size() == 0); say("empty", k, q.size()); end join_none
      #(k + 1);
      case (k)
        0: void'(q.pop_front());
        1: void'(q.pop_back());
        2: q.delete();
        3: q.delete(0);
        4: q = {};
        5: q = '{};
        6: clear(q);
        default: q = q[1:$];
      endcase
      #40;
    endtask
    task automatic dynamic(int k);
      int d[] = new[1];
      fork begin wait (d.size() > 1 || d[0] == 5); say("dynamic", k, d.size()); end join_none
      #(k + 1);
      case (k)
        0: d = new[3];
        1: d = new[3](d);
        2: d[0] = 5;
        3: foreach (d[i]) d[i] = 5;
        4: d = '{1, 2};
        5: grow(d, 4);
        6: fill_d(d, 4);
        7: {>>{d}} = {32'd1, 32'd2};
        8: d[0] += 5;
        default: d = {d, 32'd1};
      endcase
      #40;
    endtask
    task automatic members(int k);
      rec_t r[$]; box h[$]; string s[$]; box b;
      b = new; h.push_back(b); r.push_back('{1, 1}); s.push_back("x");
      fork
        begin wait (r.size() && r[0].a == 5); say("struct", k, r[0].b); end
        begin wait (h.size() && h[0].v == 5); say("object", k, h.size()); end
        begin wait (s.size() && s[0] == five); say("string", k, s.size()); end
      join_none
      #(k + 1);
      case (k)
        0: begin r[0].a = 5; #1 h[0].v = 5; #1 s[0] = "five"; end
        1: begin r[0] = '{5, 2}; #1 b.v = 5; #1 s = '{"five"}; end
        default: begin
          r.push_front('{5, 3});
          #1 begin box n = new; n.v = 5; h.push_front(n); end
          #1 s.push_front("five");
        end
      endcase
      #40;
    endtask
    task automatic table_of(int k);
      int a[int]; int m[$][$];
      fork
        begin wait (a.num() > 0); say("table", k, a.num()); end
        begin wait (a.exists(3)); say("entry", k, a[3]); end
        begin wait (m.size() > 0 && m[0].size() > 1); say("rows", k, m[0].size()); end
      join_none
      #(k + 1);
      a[2] = 1; #1 a[3] = 4; #1 m.push_back('{1}); #1 m[0].push_back(2);
      #40;
    endtask
    function automatic int sum(int x[$]); sum = 0; foreach (x[i]) sum += x[i]; endfunction
    // Calls and other objects next to the collection.
    task automatic mixed(int k);
      int q[$];
      fork
        begin wait (sum(q) > 5); say("call", k, q.size()); end
        begin wait (q.size() > 0 && box_of.num() > 0); say("mailbox", k, q.size()); end
        begin wait (q.size() > 1 && ev.triggered); say("event", k, q.size()); end
        begin key.get(1); wait (q.size() > 2 && q[2] == k + 9); say("key", k, q.size()); end
        begin wait (q.size() > late && kept.size() == 3); say("property", k, late); late = 0; end
      join_none
      #1 box_of.put(1);
      #1 q.push_back(1);
      #1 -> ev;
      #1 q.push_back(2);
      #1 -> ev;
      #1 q.push_back(k + 8);
      #1 q[2]++;
      #1 key.put(1);
      #1 late = 1;
      #1 kept.push_back(1);
      #5 void'(kept.pop_back()); void'(box_of.try_get(late)); late = 9;
    endtask
    static task kept_queue(int k);
      static int q[$];
      q.delete();
      fork begin wait (q.size() > 1); $display("T|%0t static %0d: %0d", $time, k, q.size()); end join_none
      #1 q.push_back(k); #1 q.push_back(k);
      #5;
    endtask
  endclass
endpackage
module top;
  import p::*;
  writer w = new;
  initial begin
    w.all();
    $display("T|%0t end", $time);
    $finish;
  end
endmodule
"#;

const WRITES_LINES: &str = r#"T|1 first 0: 5
T|2 first 1: 5
T|3 first 2: 5
T|4 first 3: 5
T|5 first 4: 1
T|6 first 5: 5
T|7 first 6: 5
T|8 first 7: 5
T|9 first 8: 5
T|10 first 9: 5
T|11 first 10: 5
T|12 first 11: 5
T|14 first 12: 5
T|15 first 14: 5
T|15 first 13: 5
T|16 first 15: 5
T|57 element 0: 2
T|58 element 1: 2
T|59 element 2: 2
T|60 element 3: 2
T|61 element 4: 2
T|62 element 5: 1
T|63 element 6: 2
T|64 element 7: 2
T|65 element 8: 1
T|66 element 9: 2
T|67 element 10: 2
T|68 element 11: 1
T|109 empty 0: 0
T|110 empty 1: 0
T|111 empty 2: 0
T|112 empty 3: 0
T|113 empty 4: 0
T|114 empty 5: 0
T|115 empty 6: 0
T|116 empty 7: 0
T|157 dynamic 0: 3
T|158 dynamic 1: 3
T|159 dynamic 2: 1
T|160 dynamic 3: 1
T|161 dynamic 4: 2
T|162 dynamic 5: 4
T|163 dynamic 6: 4
T|164 dynamic 7: 2
T|165 dynamic 8: 1
T|166 dynamic 9: 2
T|207 struct 0: 1
T|208 object 0: 1
T|209 string 0: 1
T|250 table 0: 1
T|251 entry 0: 4
T|253 rows 0: 2
T|295 mailbox 0: 1
T|298 event 0: 2
T|299 call 0: 3
T|301 key 0: 3
T|303 property 0: 1
T|310 static 0: 2
T|317 struct 1: 2
T|318 object 1: 1
T|319 string 1: 1
T|361 table 1: 1
T|362 entry 1: 4
T|364 rows 1: 2
T|406 mailbox 1: 1
T|409 event 1: 2
T|410 call 1: 3
T|412 key 1: 3
T|414 property 1: 1
T|421 static 1: 2
T|429 struct 2: 3
T|430 object 2: 2
T|431 string 2: 2
T|474 table 2: 1
T|475 entry 2: 4
T|477 rows 2: 2
T|519 mailbox 2: 1
T|522 event 2: 2
T|523 call 2: 3
T|525 key 2: 3
T|527 property 2: 1
T|534 static 2: 2
T|539 end"#;

/// §7.5, §7.10, §13.5.2: every way to write a collection of the waiting task,
/// from the task itself, a callee, a callee of that, or a child.
#[test]
fn every_write_to_a_local_collection_ends_its_wait() {
    resumes_as_if_polled(WRITES, WRITES_LINES);
}

const MOVED: &str = r#"
`timescale 1ns/1ns
// Virtual interfaces named like an instance (`vif`, `spare`) and not (`h`),
// pointed at another instance while a wait on them is parked.
interface bus_if(input logic clk);
  logic [3:0] data = 0;
  clocking cb @(posedge clk);
    input data;
  endclocking
endinterface
package handles;
  virtual bus_if spare;
endpackage
import handles::*;
class cfg_t;
  virtual bus_if vif;
endclass
class base_t;
  virtual bus_if spare;
endclass
class agent extends base_t;
  virtual bus_if vif;
  virtual bus_if none;
  static virtual bus_if h;
  cfg_t cfg = new, next_cfg = new;
  task automatic watch(string what, int k);
    case (what)
      "property": wait (vif.cb.data == k);
      "this": wait (this.vif.cb.data == k);
      "bit": wait (vif.cb.data[3]);
      "inherited": wait (spare.cb.data == k);
      "static": wait (h.cb.data == k);
      "object": wait (cfg.vif.cb.data == k);
      "null": wait (none != null && none.cb.data == k);
    endcase
    $display("T|%0t %s %0d", $time, what, k);
  endtask
endclass
class user;
  static virtual bus_if vif;
  task automatic watch(int k);
    wait (vif.cb.data == k);
    $display("T|%0t static of the instance's name %0d", $time, k);
  endtask
  task automatic watch_package(int k);
    wait (handles::spare.cb.data == k);
    $display("T|%0t package %0d", $time, k);
  endtask
endclass
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  bus_if vif(clk), other(clk), third(clk);
  bus_if spare(clk);
  agent a = new;
  user u = new;
  int busy;
  initial begin
    other.data = 9;
    a.vif = vif; a.spare = spare; agent::h = vif; a.cfg.vif = vif; a.next_cfg.vif = other;
    user::vif = vif; handles::spare = top.spare;
    fork
      a.watch("property", 9); a.watch("this", 9); a.watch("bit", 9); a.watch("inherited", 9);
      a.watch("static", 9); a.watch("object", 9); a.watch("null", 9);
      u.watch(9); u.watch_package(9);
      a.watch("property", 3); a.watch("inherited", 3); a.watch("static", 3); a.watch("object", 3);
      u.watch(3); u.watch_package(3);
    join_none
    // The values are there already: only the handles change.
    #1002 a.vif = other;
    #20 a.spare = other;
    #20 agent::h = other;
    #20 a.cfg = a.next_cfg;
    #20 a.none = other;
    #20 user::vif = other;
    #20 handles::spare = other;
    // A wait still parked follows its new instance, then a third one.
    #20 other.data = 5;
    #20 a.vif = third; a.spare = third; agent::h = third; a.cfg.vif = third;
    user::vif = third; handles::spare = third;
    #20 other.data = 3;
    #20 third.data = 3;
    #20 $display("T|%0t end", $time);
    $finish;
  end
  initial repeat (900) #1 busy++;
endmodule
"#;

const MOVED_LINES: &str = r#"T|1002 property 9
T|1002 this 9
T|1002 bit 9
T|1022 inherited 9
T|1042 static 9
T|1062 object 9
T|1082 null 9
T|1102 static of the instance's name 9
T|1122 package 9
T|1205 property 3
T|1205 inherited 3
T|1205 static 3
T|1205 object 3
T|1205 static of the instance's name 3
T|1205 package 3
T|1222 end"#;

/// §25.9: a wait through a virtual interface ends when the handle is pointed at
/// an instance whose sample makes it true, whatever holds the handle and also
/// when the instance it named before has the handle's own name.
#[test]
fn a_moved_virtual_interface_ends_its_wait() {
    let (gated, polled) = resumes_as_if_polled(MOVED, MOVED_LINES);
    // The waits on a property of an object keep their gate.
    assert!(gated < polled * 3 / 4, "gated {gated}, polled {polled}");
}

const IDLE: &str = r#"
`timescale 1ns/1ns
// Waits that stay false while their design is busy: a sample that keeps its
// value next to a net that does not, and collections of the waiting task.
interface bus_if(input logic clk);
  logic [3:0] data = 0, noise = 0;
  logic valid = 0;
  clocking cb @(posedge clk);
    input data, valid;
  endclocking
endinterface
class agent;
  virtual bus_if vif;
  bit go;
  int id;
  static int woken;
  task automatic watch();
    int todo[$];
    int table_of[] = new[2];
    fork
      begin wait (vif.cb.valid && vif.cb.data == id); woken++; todo.push_back(id); end
      begin wait (todo.size() > 0); woken++; table_of = new[3]; end
      begin wait (go && table_of.size() == 3); woken++; end
    join
    $display("T|%0t agent %0d done", $time, id);
  endtask
endclass
module top;
  logic clk = 0;
  always #1 clk = ~clk;
  bus_if bus(clk);
  agent a[12];
  int busy;
  initial begin
    foreach (a[i]) begin
      a[i] = new; a[i].vif = bus; a[i].id = i;
      fork automatic int k = i; a[k].watch(); join_none
    end
    repeat (400) begin #1; bus.noise++; busy++; end
    $display("T|%0t woken=%0d busy=%0d", $time, agent::woken, busy);
    foreach (a[i]) begin
      @(posedge clk); bus.valid <= 1; bus.data <= i;
      a[i].go = 1;
    end
    #10 $display("T|%0t woken=%0d", $time, agent::woken);
    $finish;
  end
endmodule
"#;

const IDLE_LINES: &str = r#"T|400 woken=0 busy=400
T|403 agent 0 done
T|405 agent 1 done
T|407 agent 2 done
T|409 agent 3 done
T|411 agent 4 done
T|413 agent 5 done
T|415 agent 6 done
T|417 agent 7 done
T|419 agent 8 done
T|421 agent 9 done
T|423 agent 10 done
T|425 agent 11 done
T|433 woken=36"#;

#[test]
fn idle_waits_are_not_evaluated_again() {
    let (gated, polled) = resumes_as_if_polled(IDLE, IDLE_LINES);
    // 36 waits; without the gate each is evaluated at least once per time step.
    assert!(polled > 10_000, "polled {polled}");
    assert!(gated <= 1000, "gated {gated}");
}

/// The gate and the place in the time step are part of a checkpoint.
#[test]
fn a_restored_wait_is_gated() {
    let dir = scratch();
    std::fs::write(dir.join("design.sv"), IDLE).expect("write design");
    let saved = run_in(&dir, "1", &["--save-at", "50ns,state.ckpt"]);
    let restored = run_in(&dir, "2", &["--restore", "state.ckpt"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(saved.lines, expected(IDLE_LINES));
    assert_eq!(restored.lines, expected(IDLE_LINES));
    let evaluated = evaluations(&restored);
    assert!(evaluated <= 1000, "evaluated {evaluated}");
}

const SIGNALS: &str = r#"
`timescale 1ns/1ns
// Waits of a module on clocking inputs, false for a long time while the
// design is busy: their gate holds signals only, no name.
interface bus_if(input logic clk);
  logic [3:0] data = 0, noise = 0;
  clocking cb @(posedge clk);
    input data;
  endclocking
endinterface
module top;
  logic clk = 0;
  always #1 clk = ~clk;
  bus_if bus(clk);
  int busy;
  for (genvar i = 1; i <= 8; i++) begin : g
    initial begin
      wait (bus.cb.data == i);
      $display("T|%0t wait %0d", $time, i);
    end
  end
  initial begin
    repeat (400) begin #1; bus.noise++; busy++; end
    for (int i = 1; i <= 8; i++) begin @(posedge clk); bus.data <= i; end
    #10 $display("T|%0t end", $time);
    $finish;
  end
endmodule
"#;

const SIGNALS_LINES: &str = r#"T|403 wait 1
T|405 wait 2
T|407 wait 3
T|409 wait 4
T|411 wait 5
T|413 wait 6
T|415 wait 7
T|417 wait 8
T|425 end"#;

/// `XEZIM_COND_GATE` of the restoring run decides, whatever the saving run
/// used: a restored wait is polled under `0` and gated otherwise.
#[test]
fn a_restored_wait_follows_the_mode_of_its_run() {
    let dir = scratch();
    std::fs::write(dir.join("design.sv"), SIGNALS).expect("write design");
    for (save, restore) in [("1", "0"), ("2", "0"), ("0", "1"), ("0", "2")] {
        let saved = run_in(&dir, save, &["--save-at", "50ns,state.ckpt"]);
        let restored = run_in(&dir, restore, &["--restore", "state.ckpt"]);
        assert_eq!(saved.lines, expected(SIGNALS_LINES));
        assert_eq!(restored.lines, expected(SIGNALS_LINES));
        // The count includes the first 50 ns, some 2,500 when polled.
        let evaluated = evaluations(&restored);
        assert_eq!(
            evaluated > 10_000,
            restore == "0",
            "saved with {save}, restored with {restore}: evaluated {evaluated}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
