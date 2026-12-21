//! §6.21, §13.5, §13.5.1: a method whose unpacked-struct formal has the name
//! of its caller's struct local, as UVM's `uvm_printer::format_row(
//! uvm_printer_row_info row)` has when `uvm_table_printer::m_emit_element`
//! calls it under `UVM_ENABLE_DEPRECATED_API`. The formal's type data
//! displaces the caller's local's, and each return of a frame that declares
//! the local installs the local's again. That swap scanned the design's
//! member and packed-layout tables for `row.*` keys every time, so on a large
//! design the table printer took most of the run.
//! The swap now reads only the keys a declaration of the name or a formal
//! registered, so `local_meta_scans` no longer grows with the rows printed.
//! The argument is a copy: the callee's writes to its formal leave the
//! caller's struct as it was. Expected values are Verilator 5.046's.
use std::process::Command;

const ROWS: &str = r#"
package rows_pkg;
  typedef struct {
    int    level;
    string name;
    string val;
  } row_t;

  class node;
    string name;
    node kids[$];
    function new(string n);
      name = n;
    endfunction
  endclass

  class printer;
    int calls;
    string seen;
    extern virtual function string format_row(row_t row);
  endclass

  function string printer::format_row(row_t row);
    calls++;
    if (calls <= 3) seen = {seen, $sformatf("%0d:%s:%s;", row.level, row.name, row.val)};
    row.level = -1;
    row.name = "clobbered";
    row.val = "";
    return (row.level == -1) ? "" : "bad";
  endfunction

  class table_printer extends printer;
    function string emit(node n, int unsigned level);
      row_t row;
      string user_format;
      string result;
      row.level = level;
      row.name = n.name;
      row.val = $sformatf("'h%0h", level * 3);
      user_format = format_row(row);
      if (user_format != "") result = {user_format, "\n"};
      else result = $sformatf("T|%0d %s %s\n", row.level, row.name, row.val);
      foreach (n.kids[i]) result = {result, emit(n.kids[i], level + 1)};
      return result;
    endfunction
  endclass
endpackage

module top;
  import rows_pkg::*;
  initial begin
    table_printer p = new;
    node root = new("root");
    string s;
    int rows = 3;
    node k, g;
    void'($value$plusargs("ROWS=%d", rows));
    for (int i = 0; i < rows; i++) begin
      k = new($sformatf("k%0d", i));
      g = new($sformatf("g%0d", i));
      k.kids.push_back(g);
      root.kids.push_back(k);
    end
    s = p.emit(root, 0);
    $display("T|calls=%0d len=%0d", p.calls, s.len());
    $display("T|seen=%s", p.seen);
    $write("%s", s);
    $finish;
  end
endmodule
"#;

/// The `T|` lines and `[PROF] local_meta_scans` of a run printing `rows`
/// two-level subtrees.
fn run(rows: u32) -> (Vec<String>, u64) {
    let dir = std::env::temp_dir().join(format!(
        "xezim_struct_formal_named_like_local_{}_{rows}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, ROWS).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .arg(format!("+ROWS={rows}"))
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
    let scans = text
        .lines()
        .find_map(|l| l.split("local_meta_scans=").nth(1))
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or_else(|| panic!("missing local_meta_scans:\n{text}"));
    (lines, scans)
}

/// Verilator 5.046's output for `+ROWS=<rows>`.
fn want(rows: u32) -> Vec<String> {
    let mut tree = vec!["T|0 root 'h0".to_string()];
    for i in 0..rows {
        tree.push(format!("T|1 k{i} 'h3"));
        tree.push(format!("T|2 g{i} 'h6"));
    }
    let len: usize = tree.iter().map(|l| l.len() + 1).sum();
    let mut lines = vec![
        format!("T|calls={} len={len}", 1 + 2 * rows),
        "T|seen=0:root:'h0;1:k0:'h3;2:g0:'h6;".to_string(),
    ];
    lines.extend(tree);
    lines
}

#[test]
fn struct_formal_named_like_callers_local_swaps_without_scanning_the_tables() {
    let (lines, scans) = run(4);
    assert_eq!(lines, want(4));
    // Four times the rows: four times the swaps, not one more scan.
    let (lines16, scans16) = run(16);
    assert_eq!(lines16, want(16));
    assert_eq!(
        scans16, scans,
        "local_meta_scans grew with the rows printed"
    );
    assert!(scans <= 4, "local_meta_scans={scans}");
}

/// The swap clears what the formal registered under the shared name: a
/// formal whose struct member `m` has another packed shape (`[3:0][1:0]`)
/// than the caller's (`[1:0][3:0]`) leaves `row.m[1]` selecting the caller's
/// nibble at every depth, before and after the deeper calls return.
#[test]
fn struct_formal_with_another_member_shape_leaves_callers_selects() {
    let src = r#"
package geom_pkg;
  typedef struct {
    logic [1:0][3:0] m;
    int tag;
  } a_t;
  typedef struct {
    logic [3:0][1:0] m;
    int tag;
  } b_t;
  class c;
    virtual function int f(b_t row);
      int r;
      r = row.m[3];
      row.m[1] = 2'b11;
      return r;
    endfunction
    function string walk(int depth);
      a_t row;
      b_t tmp;
      string s;
      row.m = 8'hA5;
      row.tag = depth;
      tmp.m = 8'h3C;
      tmp.tag = 0;
      s = $sformatf("d%0d f=%0d m1=%h m0=%h", depth, f(tmp), row.m[1], row.m[0]);
      if (depth < 2) s = {s, "\n", walk(depth + 1)};
      s = {s, $sformatf("\nd%0d after m1=%h m0=%h tag=%0d", depth, row.m[1], row.m[0], row.tag)};
      return s;
    endfunction
  endclass
endpackage
module top;
  import geom_pkg::*;
  initial begin
    c o = new;
    $display("%s", o.walk(0));
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 1000).expect("simulate failed");
    let msgs: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    let text = msgs.join("\n");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines,
        [
            "d0 f=0 m1=a m0=5",
            "d1 f=0 m1=a m0=5",
            "d2 f=0 m1=a m0=5",
            "d2 after m1=a m0=5 tag=2",
            "d1 after m1=a m0=5 tag=1",
            "d0 after m1=a m0=5 tag=0",
        ],
        "output={text:?}"
    );
}

/// A packed member only the formal's struct has (`extra`, `logic [3:0][7:0]`)
/// registers `row.extra` keys no cached declaration of the caller's `row`
/// holds, so only the keys the formal noted tell the swap to clear them. The
/// caller's selects stay its own, and once the deeper frame's return has
/// installed the caller's local again, no `row.extra` entry is left.
#[test]
fn struct_formal_only_member_leaves_no_entries_after_the_swap() {
    let src = r#"
package only_pkg;
  typedef struct {
    logic [1:0][3:0] m;
    int tag;
  } a_t;
  typedef struct {
    logic [1:0][3:0] m;
    logic [3:0][7:0] extra;
  } b_t;
  class c;
    virtual function int f(b_t row);
      return row.extra[1];
    endfunction
    function string walk(int depth);
      a_t row;
      b_t tmp;
      string s;
      row.m = 8'hA5;
      row.tag = depth;
      tmp.m = 0;
      tmp.extra = 32'h12345678;
      s = $sformatf("d%0d f=%h m1=%h m0=%h", depth, f(tmp), row.m[1], row.m[0]);
      if (depth < 1) s = {s, "\n", walk(depth + 1)};
      s = {s, $sformatf("\nd%0d after m1=%h m0=%h tag=%0d", depth, row.m[1], row.m[0], row.tag)};
      return s;
    endfunction
  endclass
endpackage
module top;
  import only_pkg::*;
  initial begin
    c o = new;
    $display("%s", o.walk(0));
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 1000).expect("simulate failed");
    let msgs: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    let text = msgs.join("\n");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines,
        [
            "d0 f=00000056 m1=a m0=5",
            "d1 f=00000056 m1=a m0=5",
            "d1 after m1=a m0=5 tag=1",
            "d0 after m1=a m0=5 tag=0",
        ],
        "output={text:?}"
    );
    assert_eq!(sim.packed_member_meta_keys("row"), ["row.m"]);
}
