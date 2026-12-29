//! A call a compiled method body makes to a method bound at compile time —
//! a bare call of its own class's method (§8.20) or `super.m()` (§8.15) —
//! dispatches directly to a compiled callee, seeding its registers from the
//! caller's, like a call through a handle does. Every such call went through
//! the interpreter's argument binding instead. Expected T| lines are the
//! reference simulator's; `vm_direct_calls` counts the direct dispatches.
use std::process::Command;

const DESIGN: &str = r#"
class base;
  int calls;
  function int step(int a); return a + 1; endfunction
  virtual function int vstep(int a); return a + 10; endfunction
  function int nv(int a); return a + 100; endfunction
  function int run(int n);
    int s = 0;
    for (int i = 0; i < n; i++) begin
      s = step(s);
      s = vstep(s);
      s = nv(s);
    end
    return s;
  endfunction
endclass
class derived extends base;
  virtual function int vstep(int a); return super.vstep(a) + 1000; endfunction
  function int nv(int a); return a + 5; endfunction
  function int run2(int n);
    int s = 0;
    for (int i = 0; i < n; i++) begin
      s = nv(s);
      s = super.nv(s);
      s = super.step(s);
    end
    return s;
  endfunction
endclass
module top;
  initial begin
    automatic base b = new;
    automatic derived d = new;
    automatic base bd = d;
    $display("T|base=%0d", b.run(200));
    $display("T|derived-via-base=%0d", bd.run(200));
    $display("T|derived=%0d", d.run2(200));
  end
endmodule
"#;

const EXPECTED: [&str; 3] = [
    "T|base=22200",
    "T|derived-via-base=222200",
    "T|derived=21200",
];

fn run(name: &str, src: &str, compiled: bool) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_scoped_{name}_{}", std::process::id()));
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
        .env("XEZIM_COMPILE_METHODS", if compiled { "1" } else { "0" })
        .env("XEZIM_FALLBACK_SITES", "1")
        .env("XEZIM_METHOD_TIER", "0")
        .env_remove("XEZIM_METHOD_CACHE")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

#[test]
fn scoped_calls_between_compiled_methods_dispatch_directly() {
    let text = run("direct", DESIGN, true);
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    assert_eq!(lines, EXPECTED);
    let direct: u64 = text
        .lines()
        .find_map(|l| l.strip_prefix("[PROF] vm_direct_calls="))
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or_else(|| panic!("missing vm_direct_calls:\n{text}"));
    // 1800 bare and `super.` calls; through the interpreter's binding, 0.
    assert!(direct >= 1500, "vm_direct_calls={direct}");
}

/// §8.10, §8.25, §13.5 and §26.3. Exercise both declaration and assignment
/// initializers, including a live package cell beside immutable parameters.
#[test]
fn scoped_functions_and_package_parameters() {
    let src = r#"
package p;
  parameter int STEP = 7;
  parameter logic [3:0] MASK = 4'b1xz0;
  parameter logic signed [4:0] NEG = -5'sd2;
  int live = 3;
  function automatic int add(input int n);
    int v = n; v += STEP; return v;
  endfunction
  function automatic int add_live(input int n);
    int v = n; v += live; return v;
  endfunction
  function automatic int shadow(input int STEP); return STEP; endfunction
  function automatic logic [3:0] mask(); return MASK; endfunction
  function automatic int neg(); return NEG; endfunction
  class api;
    static function int inc(input int n); return n+1; endfunction
    static function int wide(input logic [15:0] x); return x; endfunction
    static function int id(); return 3; endfunction
    static function int pair(input int a,b); return 10*a+b; endfunction
    static function void bump(ref int n); n+=2; endfunction
  endclass
  class api2;
    static function int id(); return 9; endfunction
  endclass
  class generic #(type T=api);
    function int call_id(); return T::id(); endfunction
  endclass
  class client;
    function int init(input int n); int v=api::inc(n); return v; endfunction
    function int split(input int n); int v; v=api::inc(n); return v; endfunction
    function int ordered(input int n); return api::pair(n,n++); endfunction
    function int sized(); return api::wide('1) + api::wide(8'hff + 8'h1); endfunction
    function int byref(input int n); api::bump(n); return n; endfunction
  endclass
endpackage
module top;
  import p::*;
  client c=new;
  generic #(api) u=new;
  generic #(api2) second=new;
  initial begin
    int sum=0;
    for(int i=0;i<100;i++) begin
      if(i==50) live=5;
      sum+=c.init(i)+c.split(i)+add(i)+add_live(i);
      if(shadow(i)!=i || mask()!==4'b1xz0 || neg()!=-2) $fatal(1,"bad parameter %d",i);
      if(c.ordered(i)!=11*i || c.byref(i)!=i+2) $fatal(1,"bad argument %d",i);
      if(c.sized()!=65791) $fatal(1,"bad input width");
      if(u.call_id()!=3 || second.call_id()!=9) $fatal(1,"bad specialization %d",i);
    end
    $display("sum=%0d",sum);
  end
endmodule
"#;
    for compiled in [false, true] {
        let text = run("functions", src, compiled);
        assert!(text.lines().any(|l| l == "sum=21100"), "{text}");
        if compiled {
            for name in [
                "client.init",
                "client.split",
                "generic.call_id",
                "client.ordered",
                "client.sized",
                "__free_fn__p.add",
                "__free_fn__p.mask",
                "__free_fn__p.neg",
            ] {
                assert!(
                    text.contains(&format!("runs-compiled scope={name}")),
                    "{text}"
                );
            }
            // The ref call retains its actual lvalue on the interpreter path.
            // Neither input-only call nor the package parameter needs it.
            for line in text.lines().filter(|l| l.starts_with("[FALLBACK]")) {
                assert!(!line.contains("reason=free_fn_pkg_variable"), "{line}");
                if line.contains("reason=scoped_call") {
                    assert!(line.contains("scope=client.byref "), "{line}");
                }
            }
        }
    }
}
