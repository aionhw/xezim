//! §9.3.2, §6.21: a forked child shares the automatic variables of the blocks
//! it was started in with its parent, in both directions and for as long as
//! either lives. Bringing the two together costs nothing for a process that has
//! no children (`fork_frame_sync_visits`).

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
        "xezim_fork_sync_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    dir
}

fn run(src: &str) -> Outcome {
    let dir = scratch();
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
    Outcome { lines, text }
}

fn expected(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

/// Parents and children that write and wait on each other's locals: across
/// a join_any, after a child has left a grandchild behind, in nested forks,
/// around a disable fork, and in two activations of one task at a time.
const SHARED: &str = r#"
`timescale 1ns/1ns
class worker;
  // The parent waits on a local that its child writes, and the reverse.
  task automatic both_ways();
    int n = 0; bit go = 0;
    fork
      begin #3 n = 1; #2 n = 2; end
      begin wait (go); $display("T|%0t child: go, n=%0d", $time, n); #1 n = 7; end
    join_none
    wait (n == 2);
    $display("T|%0t parent: n=%0d", $time, n);
    go = 1;
    wait (n == 7);
    $display("T|%0t parent: n=%0d", $time, n);
  endtask
  // Children go on after the join_any and after the block they started in.
  task automatic outlive();
    int left = 3;
    fork
      #1 left--;
      #4 left--;
      begin #6 left--; $display("T|%0t last child: left=%0d", $time, left); end
    join_any
    $display("T|%0t any: left=%0d", $time, left);
    begin
      int inner = 10;
      fork begin #2 $display("T|%0t inner=%0d", $time, inner); inner++; #1 $display("T|%0t inner=%0d", $time, inner); end join_none
      inner = 20;
      #1;
    end
    wait (left == 0);
    $display("T|%0t all: left=%0d", $time, left);
  endtask
  // A grandchild goes on after its own parent has ended.
  task automatic orphan();
    int a = 1;
    fork
      begin
        int b = 1;
        fork begin #5 $display("T|%0t grandchild: a=%0d b=%0d", $time, a, b); a = 9; end join_none
        b = 4;
        #1;
      end
    join
    a = 3;
    #1 a = 5;
    wait (a == 9);
    $display("T|%0t parent: a=%0d", $time, a);
  endtask
  task automatic nested();
    int a = 0;
    fork
      begin
        int b = 1;
        fork begin #2 b = 5; #1 a = 1; end join_none
        wait (b == 5);
        $display("T|%0t middle: a=%0d b=%0d", $time, a, b);
        wait (a == 1);
        a = 2;
      end
    join_none
    wait (a == 2);
    $display("T|%0t outer: a=%0d", $time, a);
  endtask
  task automatic stopped();
    int k = 0;
    fork forever #1 k++; join_none
    #4;
    disable fork;
    $display("T|%0t stopped: k=%0d", $time, k);
    k = 100;
    fork begin #2 $display("T|%0t second child: k=%0d", $time, k); k = 101; end join_none
    wait (k == 101);
    $display("T|%0t stopped: k=%0d", $time, k);
  endtask
endclass
module top;
  worker w = new;
  initial begin
    w.both_ways(); w.outlive(); w.orphan(); w.nested(); w.stopped();
    #10;
    // Two activations at once have locals of their own.
    fork w.both_ways(); #2 w.both_ways(); w.nested(); join
    $display("T|%0t end", $time);
    $finish;
  end
endmodule
"#;

const SHARED_LINES: &str = r#"T|5 parent: n=2
T|5 child: go, n=2
T|6 parent: n=7
T|7 any: left=2
T|9 inner=20
T|10 inner=21
T|12 last child: left=0
T|12 all: left=0
T|17 grandchild: a=5 b=4
T|17 parent: a=9
T|19 middle: a=0 b=5
T|20 outer: a=2
T|24 stopped: k=3
T|26 second child: k=100
T|26 stopped: k=101
T|38 middle: a=0 b=5
T|39 outer: a=2
T|41 parent: n=2
T|41 child: go, n=2
T|42 parent: n=7
T|43 parent: n=2
T|43 child: go, n=2
T|44 parent: n=7
T|44 end"#;

#[test]
fn children_and_parents_share_their_locals() {
    assert_eq!(run(SHARED).lines, expected(SHARED_LINES));
}

const SIBLINGS: &str = r#"
`timescale 1ns/1ns
// Forty children of one task, each with the frame of the task and a variable
// of its own. None has a child, and each stops and runs again fifty times.
class counter;
  task automatic run(output int sum);
    int total = 0;
    for (int i = 0; i < 40; i++)
      fork
        automatic int id = i;
        repeat (50) begin
          int step = id;
          #1 step++;
          total += step - id;
        end
      join_none
    wait (total == 2000);
    sum = total;
  endtask
endclass
module top;
  counter c = new;
  int sum;
  initial begin
    c.run(sum);
    $display("T|%0t sum=%0d", $time, sum);
    $finish;
  end
endmodule
"#;

#[test]
fn a_childless_process_looks_at_no_fork_child() {
    let out = run(SIBLINGS);
    assert_eq!(out.lines, ["T|50 sum=2000"]);
    // Each child used to look at its 39 siblings whenever it stopped.
    let visits = out.count("fork_frame_sync_visits");
    assert!(visits <= 10_000, "fork_frame_sync_visits={visits}");
}
