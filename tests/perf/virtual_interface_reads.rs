//! §25.9 (#2904): follow a virtual interface through a class handle in bytecode.
use std::process::Command;

pub(super) fn run(src: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_vif_read_{}_{}",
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
        .env("XEZIM_METHOD_TIER", "0")
        .env("XEZIM_PROFILE_TIMING", "1")
        .env("XEZIM_FALLBACK_SITES", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

#[test]
fn compiled_reads_follow_the_current_owner_and_interface() {
    let text = run(r#"
interface bus;
  logic [3:0] a;
  logic signed [3:0] s;
  modport mon(input a, s);
endinterface
class cfg;
  virtual bus.mon vif;
  bit en;
endclass
class reader;
  cfg c;
  virtual bus direct;
  logic [3:0] x;
  logic signed [7:0] y;
  function void sample();
    x = c.vif.a;
    y = c.vif.s;
  endfunction
  function void gated();
    x = c.en ? c.vif.a : 4'd0;
  endfunction
  function void via_arg(cfg arg);
    x = arg.vif.a;
  endfunction
  function void own();
    x = direct.a;
  endfunction
endclass
module top;
  bus a(); bus b();
  initial begin
    reader r = new;
    cfg other = new;
    a.a = 5; a.s = -2; b.a = 9; b.s = -3;
    r.c = new; r.c.vif = a; r.direct = b;
    r.sample(); $display("T %b %h", r.x, r.y);
    a.a = 4'b1xz0; r.sample(); $display("T %b", r.x);
    r.c.vif = b; r.sample(); $display("T %b %h", r.x, r.y);
    r.gated(); $display("T %b", r.x);
    r.c.en = 1; r.gated(); $display("T %b", r.x);
    other.vif = a; r.via_arg(other); $display("T %b", r.x);
    r.c = other; r.sample(); $display("T %b %h", r.x, r.y);
    r.own(); $display("T %b", r.x);
  end
endmodule
"#);
    let lines: Vec<_> = text.lines().filter(|s| s.starts_with("T ")).collect();
    assert_eq!(
        lines,
        [
            "T 0101 fe",
            "T 1xz0",
            "T 1001 fd",
            "T 0000",
            "T 1001",
            "T 1xz0",
            "T 1xz0 fe",
            "T 1001"
        ],
        "{text}"
    );
    for name in ["sample", "gated", "via_arg", "own"] {
        assert!(
            text.contains(&format!("runs-compiled scope=reader.{name}")),
            "{text}"
        );
    }
    assert!(
        !text.contains("[FALLBACK] stmt") && !text.contains("[FALLBACK] expr"),
        "{text}"
    );
    assert!(text.lines().any(|l| l.ends_with(" fallbacks=0")), "{text}");
}

#[test]
fn inherited_binding_can_be_cleared_and_rebound() {
    let text = run(r#"
interface bus;
  logic [7:0] data;
endinterface
class base;
  virtual bus vif;
endclass
class cfg extends base;
endclass
class monitor;
  cfg c;
  bit [7:0] x;
  function void sample();
    x = c.vif.data;
  endfunction
endclass
module top;
  bus a(); bus b();
  initial begin
    monitor m = new;
    m.c = new;
    a.data = 42; b.data = 17;
    m.c.vif = a; m.sample(); $display("T %0d", m.x);
    m.c.vif = null;
    if (m.c.vif != null) $fatal;
    m.c.vif = b; m.sample(); $display("T %0d", m.x);
    m.c.vif = a; a.data = 99; m.sample(); $display("T %0d", m.x);
  end
endmodule
"#);
    let lines: Vec<_> = text.lines().filter(|s| s.starts_with("T ")).collect();
    assert_eq!(lines, ["T 42", "T 17", "T 99"], "{text}");
    assert!(
        text.contains("runs-compiled scope=monitor.sample"),
        "{text}"
    );
    assert!(text.lines().any(|l| l.ends_with(" fallbacks=0")), "{text}");
}

/// §25.9, §7.4.2 — resolve each indexed owner and interface at access time.
#[test]
fn indexed_receivers_and_interface_members_compile() {
    let text = run(r#"
interface bus;
  logic [7:0] a = 5;
  logic [7:0] mem[2] = '{5, 7};
  typedef struct packed {logic [3:0] hi, lo;} word_t;
  word_t w = 8'h39;
  function logic [7:0] read(); return a; endfunction
endinterface
class cfg;
  virtual bus vif;
  static virtual bus shared_bus;
endclass
class monitor;
  cfg c, arr[2], q[$], tab[int];
  virtual bus vs[2];
  logic [7:0] a,b,d,e,f,g,h,j;
  function void sample(int i);
    a = arr[i].vif.a;
    b = q[i].vif.a;
    d = tab[i].vif.a;
    e = vs[i].a;
    f = cfg::shared_bus.a;
    g = c.vif.mem[i];
    h = c.vif.w.lo;
    j = c.vif.read();
  endfunction
endclass
module top;
  bus u(), v();
  initial begin
    monitor m=new;
    cfg other=new;
    v.a=12; other.vif=v;
    m.c=new; m.c.vif=u; cfg::shared_bus=v;
    m.arr[0]=m.c; m.q.push_back(m.c); m.tab[0]=m.c; m.vs[0]=u;
    m.arr[1]=other; m.q.push_back(other); m.tab[1]=other; m.vs[1]=v;
    for(int i=0;i<2;i++) begin
      m.sample(i);
      $display("T %0d %0d %0d %0d %0d %0d %0d %0d",m.a,m.b,m.d,m.e,m.f,m.g,m.h,m.j);
    end
  end
endmodule
"#);
    let lines: Vec<_> = text.lines().filter(|s| s.starts_with("T ")).collect();
    assert_eq!(
        lines,
        ["T 5 5 5 5 12 5 9 5", "T 12 12 12 12 12 7 9 5"],
        "{text}"
    );
    assert!(
        text.contains("runs-compiled scope=monitor.sample") && text.contains(" fallbacks=0"),
        "{text}"
    );
}

/// §25.9, §13.5.1 — an input and a local refer to the current binding.
#[test]
fn compiled_writes_and_sample_arguments_track_rebinding() {
    let text = run(r#"
interface bus;
  logic [7:0] a;
endinterface
class cfg;
  virtual bus vif;
  int data[2];
endclass
class monitor;
  cfg c;
  int x;
  function void drive();
    c.vif.a=8'ha0;
    c.vif.a[3:0]=4'h7;
    c.vif.a++;
    c.vif.a+=2;
    x=$countones(c.vif.a);
  endfunction
  function void arg(virtual bus v);
    x=v.a;
  endfunction
  function void sample();
    virtual bus v;
    v=c.vif;
    x=v.a;
  endfunction
  function void valid();
    x=c.vif!=null;
  endfunction
  function void element(int i, int v);
    c.data[i]=v;
    x=c.data[i];
  endfunction
endclass
module top;
  bus u(),v();
  initial begin
    monitor m=new;
    m.c=new;
    m.valid(); $display("T %0d",m.x);
    m.c.vif=u;
    m.drive(); $display("T %h %0d",u.a,m.x);
    v.a=8'h55;
    m.arg(v); $display("T %h",m.x);
    m.sample(); $display("T %h",m.x);
    m.c.vif=v;
    m.sample(); $display("T %h",m.x);
    m.valid(); $display("T %0d",m.x);
    m.element(1,-9); $display("T %0d",m.x);
  end
endmodule
"#);
    let lines: Vec<_> = text.lines().filter(|s| s.starts_with("T ")).collect();
    assert_eq!(
        lines,
        [
            "T 0",
            "T aa 4",
            "T 00000055",
            "T 000000aa",
            "T 00000055",
            "T 1",
            "T -9"
        ],
        "{text}"
    );
    for name in ["drive", "arg", "sample", "valid", "element"] {
        assert!(
            text.contains(&format!("runs-compiled scope=monitor.{name}")),
            "{text}"
        );
    }
    assert!(text.contains(" fallbacks=0"), "{text}");
}

/// §25.9 — a copied handle retains its target until assigned again.
#[test]
fn binding_copy_preserves_null_and_rebinding() {
    let text = run(r#"
interface bus;
  int a;
endinterface
class cfg;
  typedef virtual bus VIF;
  VIF vif;
  function void copy(cfg rhs); vif=rhs.vif; endfunction
endclass
module top;
  bus u(), v();
  initial begin
    cfg c=new;
    cfg d=new;
    u.a=1; v.a=2;
    c.vif=u; d.copy(c);
    c.vif=v; $display("T %0d",d.vif.a);
    d.copy(c); $display("T %0d",d.vif.a);
    c.vif=null; d.copy(c); $display("T %0d",d.vif==null);
  end
endmodule
"#);
    let lines: Vec<_> = text.lines().filter(|s| s.starts_with("T ")).collect();
    assert_eq!(lines, ["T 1", "T 2", "T 1"], "{text}");
    assert!(
        text.contains("runs-compiled scope=cfg.copy") && text.contains(" fallbacks=0"),
        "{text}"
    );
}

/// §7.4.1, §10.9.1, §11.5.1 — packed labels and literal slice order.
#[test]
fn compiled_member_stores_respect_slice_direction_and_unknowns() {
    let text = run(r#"
class holder;
  logic [0:3][3:0] a[2];
  int d[];
  int f[3:0];
  function void update(int i, logic [3:0] k);
    a[i][k]=4'hf;
    a[i][1+:2]=8'hab;
    d[1:2]='{11,12};
    f[3:2]='{21,22};
  endfunction
endclass
module top;
  initial begin
    holder h=new;
    h.d=new[4];
    h.a[0]=16'h1234;
    h.a[1]=16'h5678;
    h.update(0,0);
    h.update(1,4'bx);
    h.update(1,7);
    $display("T %h %h %0d %0d %0d %0d",h.a[0],h.a[1],h.d[1],h.d[2],h.f[3],h.f[2]);
  end
endmodule
"#);
    assert!(text.contains("T fab4 5ab8 11 12 21 22"), "{text}");
    assert!(
        text.contains("runs-compiled scope=holder.update") && text.contains(" fallbacks=0"),
        "{text}"
    );
}
