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

/// §6.18, §7.6, §8.25 and §21.2. Repeated calls exercise the warm
/// direct-call cache and must still see the lexical method name.
#[test]
fn scoped_format_queue_and_alias_calls() {
    let src = r#"
package p;
  function automatic string path();
    $swrite(path, "%m");
  endfunction
  class item;
    int x;
  endclass
  class maker #(int ID=0);
    static function string label(string n, int x=7);
      return $sformatf("%s_%0d_%0d", n, ID, x);
    endfunction
  endclass
  class left; typedef maker#(2) factory; endclass
  class right; typedef maker#(3) factory; endclass
  class writer;
    item jobs[$];
    function string make(string n);
      return {left::factory::label(n), right::factory::label("b",4)};
    endfunction
    function string describe(int n);
      string s;
      $swrite(s,"%m");
      return $sformatf("%M:%s:%0d:%%m",s,n);
    endfunction
    function string indirect(int n); return describe(n); endfunction
    function int replace(int n);
      item tmp[$];
      item v;
      for(int i=0;i<n;i++) begin
        v=new; v.x=i+7; tmp.push_back(v);
      end
      jobs=tmp;
      tmp.delete();
      return jobs.size();
    endfunction
  endclass
endpackage
module top;
  import p::*;
  writer w=new;
  initial begin
    for(int i=0;i<3;i++) begin
      $display("T|%s|%s|%s",path(),w.indirect(i),w.make("a"));
      if (w.replace(2-i)!=2-i) $fatal(1,"queue size");
      if (i<2 && w.jobs[0].x!=7) $fatal(1,"queue copy");
    end
  end
endmodule
"#;
    for compiled in [false, true] {
        let text = run("scope_queue", src, compiled);
        let values: Vec<_> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(values.len(), 3, "{text}");
        for (i, value) in values.iter().enumerate() {
            assert_eq!(
                *value,
                format!("T|p.path|p.writer.describe:p.writer.describe:{i}:%m|a_2_7b_3_4")
            );
        }
        if compiled {
            for scope in [
                "writer.describe",
                "writer.make",
                "writer.replace",
                "__free_fn__p.path",
            ] {
                assert!(
                    text.contains(&format!("runs-compiled scope={scope}")),
                    "{text}"
                );
            }
            assert!(
                !text
                    .lines()
                    .any(|l| l.starts_with("[FALLBACK]") && l.contains("reason=")),
                "{text}"
            );
        }
    }
}

/// §8.25: static state is shared only within a specialization.
#[test]
fn static_queue_and_symbolic_specialization() {
    let src = r#"
class names #(int ID=1);
  static string words[$];
  static function string collect(string word);
    string s="";
    words.push_back(word);
    foreach(words[i]) s={s,words[i]};
    return s;
  endfunction
  function string gather();
    string s="";
    foreach(words[i]) s={s,words[i]};
    return s;
  endfunction
endclass
class counter #(type T=int);
  static int n;
  static function int tick(); return ++n; endfunction
endclass
class user #(type T=int);
  function int tick(); return counter#(T)::tick(); endfunction
  function int other(); return counter#(string)::tick(); endfunction
endclass
module top;
  user #(int) a=new;
  user #(byte) b=new;
  names#(1) x=new;
  names#(2) y=new;
  initial for(int i=1;i<=3;i++) begin
    if (a.tick()!=i || b.tick()!=i) $fatal(1,"type parameter");
    if (a.other()!=2*i-1) $fatal(1,"shared static");
    if (b.other()!=2*i) $fatal(1,"shared static");
    void'(names#(1)::collect("xy"));
    void'(names#(2)::collect("abc"));
    $display("T|%s %s",x.gather(),y.gather());
  end
endmodule
"#;
    for compiled in [false, true] {
        let text = run("static_queue", src, compiled);
        let lines: Vec<_> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(
            lines,
            ["T|xy abc", "T|xyxy abcabc", "T|xyxyxy abcabcabc"],
            "{text}"
        );
        if compiled {
            for scope in ["user.tick", "user.other", "names.gather"] {
                assert!(
                    text.contains(&format!("runs-compiled scope={scope}")),
                    "{text}"
                );
            }
            assert!(
                !text
                    .lines()
                    .any(|l| l.starts_with("[FALLBACK]") && l.contains("reason=")),
                "{text}"
            );
        }
    }
}

fn check_method_paths(name: &str, src: &str, expected: &[&str], scopes: &[&str]) {
    for compiled in [false, true] {
        let text = run(name, src, compiled);
        let lines: Vec<_> = text.lines().filter_map(|l| l.strip_prefix("T|")).collect();
        assert_eq!(lines, expected, "{text}");
        if compiled {
            for scope in scopes {
                let key = format!("scope={scope}");
                let mut ran = false;
                for line in text
                    .lines()
                    .filter(|l| l.split_whitespace().any(|w| w == key))
                {
                    assert!(!line.contains("reason="), "{text}");
                    ran |= line.contains("runs-compiled");
                }
                assert!(ran, "missing compiled {scope}: {text}");
            }
        }
    }
}

#[test]
fn lexical_clock_and_instance_events() {
    let src = r#"
`timescale 1ns/1ps
package p;
 class source;
   event e;
   time seen;
   function void pulse(); ->e; seen=$realtime; endfunction
   function void post(); ->>e; endfunction
   function realtime now(); return $realtime; endfunction
   function time stamp(); return $time; endfunction
   function int low(); return $stime; endfunction
 endclass
endpackage
`timescale 1ps/1ps
module top;
 import p::*;
 source a=new;
 source b=new;
 int hits=0;
 initial forever begin @(a.e); hits++; end
 initial begin
   #1600;
   b.pulse();
   #1;
   $display("T|%0.3f %0d %0d %0d %0d",a.now(),a.stamp(),a.low(),b.seen,hits);
   a.pulse();
   #1;
   $display("T|active %0d",hits);
   a.post();
   $display("T|before %0d",hits);
   #1;
   $display("T|after %0d",hits);
   $finish;
 end
endmodule
"#;
    check_method_paths(
        "clock",
        src,
        &["1.601 2 2 2 0", "active 1", "before 1", "after 2"],
        &[
            "source.pulse",
            "source.post",
            "source.low",
            "source.stamp",
            "source.now",
        ],
    );
}

#[test]
fn typedef_calls_evaluate_once_per_specialization() {
    let src = r#"
class packet;
 int id;
 function new(int i); id=i; endfunction
endclass
class service #(int K=17);
 static int hits;
 static function int count();return K+(++hits);endfunction
 static function int read(packet p);return p.id+K;endfunction
endclass
class basic;
 static function int value();return 9;endfunction
endclass
class user #(int N=2);
 typedef service#(N) api;
 typedef basic plain;
 function int run(packet p);return api::count()+api::read(p)+plain::value();endfunction
 function int direct(packet p);
   return service#(N)::count()+service#(N)::read(p)+plain::value();
 endfunction
endclass
module top;
 user#(2) a=new;
 user#(8) b=new;
 packet p=new(4);
 initial begin
   repeat(3) $display("T|%0d %0d",a.run(p),b.run(p));
   $display("T|%0d %0d",a.direct(p),b.direct(p));
 end
endmodule
"#;
    check_method_paths(
        "calls",
        src,
        &["18 30", "19 31", "20 32", "21 33"],
        &["user.run", "user.direct"],
    );
}

#[test]
fn concatenated_handle_queues_keep_order_and_identity() {
    let src = r#"
class item;
 int id;
 function new(int i); id=i;endfunction
endclass
class walker;
 item left[$],right[$];
 function int sum();
   item both[$];
   int total=0;
   both={left,right};
   foreach(both[i]) total=total*10+both[i].id;
   return total;
 endfunction
endclass
module top;
 walker w=new;
 item a=new(3),b=new(5);
 initial begin
  $display("T|%0d",w.sum());
  w.left.push_back(a); w.right.push_back(b);
  $display("T|%0d",w.sum());
  w.left.push_back(b); b.id=6;
  $display("T|%0d",w.sum());
 end
endmodule
"#;
    check_method_paths("concat", src, &["0", "35", "366"], &["walker.sum"]);
}

#[test]
fn specialized_static_ref_updates_the_callers_property() {
    let src = r#"
class packet;
 int val=4;
endclass
class access #(type T=packet,int STEP=3);
 static function int bump(ref int i,input T obj);
   i+=STEP;
   return obj.val+i;
 endfunction
endclass
class cursor #(type T=packet,int N=2);
 int pos;
 T data;
 function int next();
   return access#(T,N)::bump(pos,data);
 endfunction
 function int local_next();
   int pos=40;
   return access#(T,N)::bump(pos,data);
 endfunction
endclass
module top;
 cursor#(packet,7) a=new;
 cursor#(packet,5) b=new;
 packet p=new;
 initial begin
   a.data=p; b.data=p;
   repeat(2) begin
     $display("T|%0d %0d",a.next(),b.next());
     $display("T|local %0d %0d",a.local_next(),b.local_next());
     $display("T|pos %0d %0d",a.pos,b.pos);
   end
 end
endmodule
"#;
    check_method_paths(
        "ref",
        src,
        &[
            "11 9",
            "local 51 49",
            "pos 7 5",
            "18 14",
            "local 51 49",
            "pos 14 10",
        ],
        &["cursor.next"],
    );
}

#[test]
fn inherited_fields_and_static_aliases() {
    let src = r#"
package defs;
  typedef enum logic [3:0] { MAGIC=4'hb } code;
endpackage
class provider;
  static function int add(int v); return v+defs::MAGIC; endfunction
endclass
class root;
  typedef provider api;
  int id=2;
  function int from_root(); return id; endfunction
  function string label(); return "root"; endfunction
endclass
class middle extends root;
  function int inherited(); return id; endfunction
  function string describe(); return {label(),":",$sformatf("%0d",api::add(1))}; endfunction
endclass
class leaf extends middle;
  int id=7;
  function int own(); return id; endfunction
endclass
class unrelated;
  int id=99;
  function string label(); return "other"; endfunction
  function int own(); return id; endfunction
endclass
module top;
  leaf l=new;
  unrelated u=new;
  middle m=new;
  initial begin
    repeat(3) begin
      $display("T|%0d %0d %0d %0d %s",l.from_root(),l.inherited(),l.own(),u.own(),m.describe());
      l.id++;
    end
  end
endmodule
"#;
    check_method_paths(
        "inherited_fields",
        src,
        &["2 2 7 99 root:12", "2 2 8 99 root:12", "2 2 9 99 root:12"],
        &["root.from_root", "middle.inherited", "leaf.own", "unrelated.own"],
    );
}

#[test]
fn pinned_ref_visibility_across_specializations() {
    let src = r#"
class slot;
  logic [3:0] bits = 4'hf;
endclass
class writer #(int STEP = 1);
  static function logic [3:0] change(ref logic [3:0] x, input slot other);
    x += STEP;
    return other.bits;
  endfunction
endclass
class derived extends writer#(3);
endclass
module top;
  slot a = new;
  slot b = new;
  initial begin
    $display("T|wrap %h", writer#(1)::change(a.bits, a));
    $display("T|inherited %h", derived::change(a.bits, a));
    $display("T|separate %h", writer#(2)::change(a.bits, b));
    $display("T|final %h %h", a.bits, b.bits);
    a.bits = 4'bx0z1;
    $display("T|unknown %b", writer#(1)::change(a.bits, a));
  end
endmodule
"#;
    check_method_paths(
        "pinned_ref",
        src,
        &["wrap 0", "inherited 3", "separate f", "final 5 f", "unknown xxxx"],
        &[],
    );
}
