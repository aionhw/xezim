//! §13.5.2, §7.8.7: a `ref` queue formal bound to a row of a collection
//! of collections, or to a struct member queue, writes the caller's storage
//! (#1721). A row of a method-local `int a[2][$]` was released with the whole
//! local when the callee returned; a row of a dynamic array of queues that was
//! never written, a missing associative entry and a struct member `s.q` were
//! bound by copy. Expected lines are the reference simulator's.

const SRC: &str = r#"
typedef struct { int q[$]; int k; } s_t;
class item; int v; function new(int x); v = x; endfunction endclass
class c;
  s_t ps;
  int pd[][$];
  int paa[int][$];
  function void fill(ref int q[$]);
    q.push_back(1);
  endfunction
  function void outer(ref int q[$]);
    fill(q);
    q.push_back(2);
  endfunction
  function automatic void rec(ref int q[$], input int depth);
    q.push_back(depth);
    if (depth > 0) rec(q, depth - 1);
  endfunction
  function void hfill(ref item q[$]);
    item t = new(42);
    q.push_back(t);
  endfunction
  function void wr(output int q[$]);
    q = '{4, 5};
  endfunction
  function void io(inout int q[$]);
    q.push_back(6);
  endfunction
  task twait(ref int q[$]);
    q.push_back(1);
    #5;
    q.push_back(2);
  endtask
  function void run();
    int plain[$];
    int a[2][$];
    int d[][$];
    int aa[int][$];
    int qq[$][$];
    item h[2][$];
    s_t s;
    d = new[2];
    qq.push_back({});
    qq.push_back({});
    fill(plain);
    fill(a[1]);
    fill(d[1]);
    fill(aa[3]);
    fill(qq[1]);
    fill(s.q);
    $display("method local: %p %p %p %p %p %p", plain, a[1], d[1], aa[3], qq[1], s.q);
    $display("other rows: %p %0d %p %0d", a[0], d[0].size(), qq[0], aa.num());
    outer(a[0]);
    $display("chained: %p", a[0]);
    rec(d[0], 2);
    $display("recursive: %p", d[0]);
    hfill(h[1]);
    $display("handles: %0d %0d", h[1].size(), h[1][0].v);
    wr(d[1]);
    io(aa[7]);
    $display("output inout: %p %p", d[1], aa[7]);
    pd = new[2];
    fill(pd[1]);
    fill(paa[2]);
    fill(ps.q);
    $display("properties: %p %p %p", pd[1], paa[2], ps.q);
  endfunction
  task trun();
    int a[2][$];
    fork
      twait(a[0]);
      begin #2; a[0].push_back(7); end
    join
    $display("task across a delay: %p", a[0]);
  endtask
endclass

module top;
  function automatic void mfill(ref int q[$]);
    q.push_back(8);
  endfunction
  function automatic void mrun();
    int a[2][$];
    int d[][$];
    d = new[2];
    mfill(a[1]);
    mfill(d[0]);
    $display("module function: %p %p", a[1], d[0]);
  endfunction
  initial begin
    int d[][$];
    int aa[string][$];
    s_t s;
    c o = new;
    o.run();
    o.trun();
    mrun();
    d = new[1];
    mfill(d[0]);
    mfill(aa["k"]);
    mfill(s.q);
    $display("initial block: %p %p %p", d[0], aa["k"], s.q);
  end
endmodule"#;

const EXPECTED: [&str; 10] = [
    "method local: '{1} '{1} '{1} '{1} '{1} '{1}",
    "other rows: '{} 0 '{} 1",
    "chained: '{1, 2}",
    "recursive: '{2, 1, 0}",
    "handles: 1 42",
    "output inout: '{4, 5} '{6}",
    "properties: '{1} '{1} '{1}",
    "task across a delay: '{1, 7, 2}",
    "module function: '{8} '{8}",
    "initial block: '{8} '{8} '{8}",
];

#[test]
fn ref_formal_bound_to_local_collection_row() {
    let result = xezim::simulate(SRC, 1_000).unwrap();
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|entry| entry.message.as_str())
        .collect();
    assert_eq!(lines, EXPECTED);
}

#[test]
fn ref_formal_bound_to_local_collection_row_interpreted() {
    let path = std::env::temp_dir().join(format!(
        "xezim_ref_local_coll_row_{}.sv",
        std::process::id()
    ));
    std::fs::write(&path, SRC).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--simulate", "-s", "top"])
        .arg(&path)
        .env("XEZIM_COMPILE_METHODS", "0")
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<_> = stdout
        .lines()
        .filter(|l| {
            EXPECTED
                .iter()
                .any(|e| l.starts_with(e.split(':').next().unwrap()))
        })
        .collect();
    assert_eq!(lines, EXPECTED, "{stdout}");
}
