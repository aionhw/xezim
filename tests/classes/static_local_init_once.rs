//! A class method's static local with an initializer (IEEE 1800-2023 §6.21,
//! §6.8, §8.7, §8.10, §8.25).
//!
//! A static variable of a subroutine is one variable shared by every call of
//! the subroutine, and of every object for a class method (§6.21, §8.10); its
//! declaration initializer runs once (§6.8), not on every call. Each
//! specialization of a parameterized class has its own (§8.25).
//!
//! The method compiler refused any method with such a declaration, so the
//! whole method ran in the interpreter, such as UVM's
//! `uvm_table_printer::m_emit_element`, which declares
//! `static uvm_printer_element_proxy proxy = new("proxy");`. And the
//! interpreter ran the initializer of a class handle or a string again on
//! every call, then dropped the result: `static C h = new;` constructed an
//! object per call.
//!
//! A compiled method keeps a static it writes in a register and stores it on
//! exit, so a constructor that calls the method back (§8.7) updated the
//! stored value and the outer call then overwrote it. And a static handle
//! whose type parameter names a specialization (`T` bound to `Spec#(1)`)
//! still ran its constructor on every call.
//!
//! The design checks itself; Verilator 5.046 (`--binary --timing`) passes
//! every check. It runs the initializers before time 0 (§6.8); xezim runs one
//! on the first call that reaches the declaration, so the checks look only at
//! values after that. It runs with the default method tiering, with every
//! method compiled on its first call, and with none compiled, and a last run
//! checks that the methods ran compiled.

use std::process::Command;

const SRC: &str = r##"module top;
  int errors = 0;
  task automatic check(input string what, input longint got, input longint want);
    if (got !== want) begin
      errors++;
      $display("FAIL %s: got %0d, want %0d", what, got, want);
    end else $display("PASS %s", what);
  endtask

  class Counted;
    static int made = 0;
    int serial;
    function new();
      made++;
      serial = made;
    endfunction
    function int get_serial();
      return serial;
    endfunction
  endclass

  int side = 0, side2 = 0;
  function automatic int bump();
    side++;
    return side * 10;
  endfunction
  function automatic int bump2();
    side2++;
    return side2 * 10;
  endfunction

  class User;
    int last_serial, last_e;
    string last_s;
    // Constant, string and expression initializers; no call out of the
    // body.
    function int count();
      static int n = 5;
      static string s = "ab";
      static int e = 3 * 4 + 1;
      n++;
      s = {s, "x"};
      last_s = s;
      last_e = e;
      return n;
    endfunction
    // A handle constructed by `new` and a function-call initializer, both
    // only read afterwards, in a body that calls out.
    function int hit();
      static Counted proxy = new;
      static int f0 = bump();
      last_serial = proxy.get_serial();
      return f0;
    endfunction
    // A function-call initializer of a static the body writes.
    function int bumped();
      static int f = bump2() + 1;
      f++;
      return f;
    endfunction
    // A read-only static and a handle used only through its members.
    function int ro(int k);
      static int base = 7 * 6;
      static Counted p = new;
      return base + k + p.serial * 0;
    endfunction
    // Recursion on the first call: the inner calls must find the handle
    // already constructed.
    function int rec(int depth);
      static Counted p2 = new;
      int r = 0;
      if (depth > 0) r = rec(depth - 1);
      return r + p2.get_serial();
    endfunction
    // A static declared in a nested block runs its initializer when the
    // block is first entered.
    function int nested(bit go);
      int r = -1;
      if (go) begin
        static Counted q = new;
        r = q.get_serial();
      end
      return r;
    endfunction
  endclass

  class P #(int W = 1);
    function int m();
      static int k = 10;
      k++;
      return k * 10 + W;
    endfunction
  endclass

  // A static the body writes, beside a `new` whose constructor calls the
  // method back (§8.7): the inner call's update must survive the outer call.
  typedef class Ticker;
  class Echo;
    function new(Ticker t, bit to_tock);
      if (t != null) begin
        if (to_tock) void'(t.tock(0));
        else void'(t.tick(0));
      end
    endfunction
  endclass
  class Ticker;
    function int tick(bit reenter);
      static int n = 0;
      Echo e;
      n++;
      if (reenter) e = new(this, 0);
      return n;
    endfunction
    // The same without an initializer.
    function int tock(bit reenter);
      static int m;
      Echo e;
      m++;
      if (reenter) e = new(this, 1);
      return m;
    endfunction
  endclass

  // A static handle declared through a type parameter bound to a
  // specialization (§8.25): its constructor runs once too.
  class Tally;
    static int made;
  endclass
  class Spec #(int V = 0);
    int serial;
    function new();
      Tally::made++;
      serial = Tally::made * 10 + V;
    endfunction
  endclass
  class Box #(type E = int);
    E e;
    int serial;
    function new();
      Tally::made++;
      serial = Tally::made * 10 + 7;
    endfunction
  endclass
  class Holder #(type T = int);
    static function T make();
      T x = new;
      return x;
    endfunction
    function int get();
      static T h = new;
      return h.serial;
    endfunction
    // A call initializer.
    function int fetch();
      static T k = make();
      return k.serial;
    endfunction
  endclass

  initial begin
    User a, b;
    P #(1) p1;
    P #(2) p2;
    Ticker t;
    Holder #(Spec #(1)) h1;
    Holder #(Spec #(2)) h2;
    Holder #(Box #(byte)) h3;
    int v, w, s1, s2;
    a = new;
    b = new;
    p1 = new;
    p2 = new;
    v = a.count();
    w = b.count();
    check("objects share the counter", w, 7);
    repeat (3000) v = a.count();
    w = b.count();
    check("counter after many calls", w, 3008);
    check("string initializer", b.last_s.len(), 2 + 3003);
    check("expression initializer", b.last_e, 13);
    v = a.hit();
    s1 = a.last_serial;
    check("function initializer", v, 10);
    repeat (3000) v = b.hit();
    check("function initializer kept", v, 10);
    check("objects share the handle", b.last_serial, s1);
    v = a.bumped();
    repeat (3000) w = b.bumped();
    check("written function initializer", {v, w}, {32'd12, 32'd3012});
    s1 = a.rec(3);
    s2 = b.rec(2);
    check("recursion sees one handle", s1 * 3, s2 * 4);
    v = 0;
    repeat (3000) v += a.ro(1);
    check("read-only static", v, 3000 * 43);
    check("nested block not entered", a.nested(0), -1);
    v = a.nested(1);
    repeat (3000) w = b.nested(1);
    check("nested block handle kept", w, v);
    check("one specialization", p1.m(), 111);
    check("other specialization", p2.m(), 112);
    check("first specialization again", p1.m(), 121);
    repeat (3000) w = p2.m();
    check("specialization after many calls", w, 30112);
    check("function initializers ran once each", {side, side2}, {32'd1, 32'd1});
    check("constructors ran once each", Counted::made, 4);
    t = new;
    repeat (1000) begin
      v = t.tick(1);
      w = t.tick(0);
    end
    check("constructor callback keeps the static", {v, w}, {32'd2999, 32'd3000});
    repeat (1000) begin
      v = t.tock(1);
      w = t.tock(0);
    end
    check("constructor callback keeps the uninitialized static", {v, w},
          {32'd2999, 32'd3000});
    h1 = new;
    h2 = new;
    h3 = new;
    s1 = h1.get();
    v = Tally::made;
    repeat (3000) s2 = h1.get();
    check("specialized handle constructed once", Tally::made - v, 0);
    check("specialized handle kept", s2, s1);
    check("specialized handle's class", s1 % 10, 1);
    s1 = h1.fetch();
    v = Tally::made;
    repeat (3000) s2 = h1.fetch();
    check("specialized handle from a call constructed once", Tally::made - v, 0);
    check("specialized handle from a call kept", s2, s1);
    s1 = h2.get();
    v = Tally::made;
    repeat (3000) s2 = h2.get();
    check("other specialization's handle constructed once", Tally::made - v, 0);
    check("other specialization's handle kept", s2, s1);
    check("other specialization's handle's class", s1 % 10, 2);
    s1 = h3.get();
    v = Tally::made;
    repeat (3000) s2 = h3.get();
    check("type-parameterized handle constructed once", Tally::made - v, 0);
    check("type-parameterized handle kept", s2, s1);
    check("type-parameterized handle's class", s1 % 10, 7);
    if (errors == 0) $display("ALL PASS");
    $finish;
  end
endmodule
"##;

fn run(env: &[(&str, &str)]) -> String {
    // Unique per call: tests run as parallel threads of one process.
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_static_init_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("top.sv");
    std::fs::write(&path, SRC).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&path)
        .env_remove("XEZIM_METHOD_TIER")
        .env_remove("XEZIM_COMPILE_METHODS")
        .env_remove("XEZIM_FALLBACK_SITES")
        .envs(env.iter().copied())
        .output()
        .expect("run xezim");
    std::fs::remove_dir_all(&dir).unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.status.success() && text.contains("ALL PASS") && !text.contains("FAIL"),
        "static local initializers ({env:?}):\n{text}"
    );
    text
}

#[test]
fn static_local_initializers() {
    run(&[]);
}

#[test]
fn static_local_initializers_compiled_first_call() {
    run(&[("XEZIM_METHOD_TIER", "0")]);
}

#[test]
fn static_local_initializers_interpreted() {
    run(&[("XEZIM_COMPILE_METHODS", "0")]);
}

/// The methods with an initialized static local run compiled: none is
/// refused for its declaration.
#[test]
fn static_local_initializers_compile() {
    let text = run(&[("XEZIM_METHOD_TIER", "0"), ("XEZIM_FALLBACK_SITES", "1")]);
    assert!(
        !text.contains("reason=static_local_init"),
        "a method was refused for a static local initializer:\n{text}"
    );
    for method in ["count", "hit", "ro", "rec", "nested"] {
        assert!(
            text.contains(&format!("runs-compiled scope=User.{method}\n")),
            "User.{method} did not run compiled:\n{text}"
        );
    }
}
