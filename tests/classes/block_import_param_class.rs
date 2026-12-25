//! IEEE 1800-2023 §26.3, §9.3.4: a package import is a block item
//! declaration. `import p::cfg;` (or `import p::*;`) inside a begin-end
//! block of an instantiated module, or of one of several tops, makes `cfg`
//! visible to the end of the block, so `cfg #(int)::hello(1)` calls the
//! package class's static method. The parser dropped the import and the
//! name was reported as an undeclared identifier.

const PKG: &str = r#"
package p;
  class cfg #(type T = int);
    static function void hello(T v); $display("hello %0d (expected)", v); endfunction
  endclass
  class plain;
    static function void hi(int v); $display("hi %0d", v); endfunction
  endclass
endpackage
package q;
  class cfg #(type T = int);
    static function void hello(T v); $display("q hello %0d", v); endfunction
  endclass
endpackage
"#;

fn messages(body: &str) -> Vec<String> {
    xezim::simulate(&format!("{PKG}{body}"), 1_000)
        .expect("simulate")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

#[test]
fn explicit_block_import_in_an_instantiated_module() {
    let out = messages(
        r#"
module a;
  initial begin
    import p::cfg;
    import p::plain;
    plain::hi(2);
    cfg #(int)::hello(1);
  end
endmodule
module top;
  a u();
endmodule
"#,
    );
    assert_eq!(out, ["hi 2", "hello 1 (expected)"]);
}

#[test]
fn block_import_with_two_tops() {
    let out = messages(
        r#"
module a;
  initial begin
    import p::cfg;
    cfg #(int)::hello(1);
  end
endmodule
module b;
  int x;
endmodule
"#,
    );
    assert_eq!(out, ["hello 1 (expected)"]);
}

/// Each block sees its own import, also when two packages declare `cfg`.
#[test]
fn each_block_uses_its_own_import() {
    let out = messages(
        r#"
module a;
  initial begin
    import q::cfg;
    cfg #(int)::hello(1);
  end
  initial begin
    import p::*;
    #1 cfg #(int)::hello(2);
  end
endmodule
module top;
  a u();
endmodule
"#,
    );
    assert_eq!(out, ["q hello 1", "hello 2 (expected)"]);
}

#[test]
fn block_import_is_not_visible_outside_its_block() {
    let err = xezim::simulate(
        &format!(
            "{PKG}{}",
            r#"
module a;
  initial begin
    import p::cfg;
    cfg #(int)::hello(1);
  end
  initial cfg #(int)::hello(2);
endmodule
module top;
  a u();
endmodule
"#
        ),
        1_000,
    )
    .err()
    .expect("no import in the second block");
    assert!(err.contains("Undeclared identifier 'cfg'"), "{err}");
}

/// §8.15, A.2.8: an import is a declaration, so `super.new` after it is still
/// the constructor's first statement.
#[test]
fn a_constructor_may_import_before_super_new() {
    let out = messages(
        r#"
class base; int b; function new(int k); b = k; endfunction endclass
class D extends base; function new(); import p::*; super.new(7); b += 1; endfunction endclass
class E extends base; function new(); int q; import p::plain; super.new(9); endfunction endclass
module top;
  D d; E e;
  initial begin d = new; e = new; $display("%0d %0d", d.b, e.b); end
endmodule
"#,
    );
    assert_eq!(out, ["8 9"]);
}

/// §8.15: a statement before `super.new` is still an error, import or not.
#[test]
fn a_statement_before_super_new_is_still_rejected() {
    let err = xezim::simulate(
        &format!(
            "{PKG}{}",
            r#"
class base; int b; function new(int k); b = k; endfunction endclass
class D extends base; function new(); import p::*; $display("x"); super.new(7); endfunction endclass
module top; D d; initial d = new; endmodule
"#
        ),
        1_000,
    )
    .err()
    .expect("a statement before super.new");
    assert!(err.contains("super.new"), "{err}");
}

/// §9.3.1, A.2.8: other declarations may follow the import, in a block, a
/// subroutine body and a constructor, whose `super.new` stays the first
/// statement (§8.15).
#[test]
fn declarations_may_follow_the_import() {
    let out = messages(
        r#"
package r;
  typedef struct {int x;} s_t;
  class base; int b; function new(int k); b = k; endfunction endclass
  class box; int m = 15; endclass
endpackage
class D extends r::base;
  function new(); import r::*; box q; super.new(7); q = new; b += q.m; endfunction
endclass
module top;
  function int f(int k); import r::*; s_t s; s.x = k; return s.x; endfunction
  initial begin
    import r::box;
    box c;
    D d;
    c = new; d = new;
    $display("%0d %0d %0d", c.m, f(3), d.b);
    for (int i = 0; i < 2; i++) begin import r::*; box h; h = new; $display("%0d", h.m + i); end
  end
endmodule
"#,
    );
    assert_eq!(out, ["15 3 22", "15", "16"]);
}

const PARAMS: &str = r#"
package v;
  parameter int PP = 12;
  localparam bit [3:0] LL = 5;
  parameter int A[2] = '{7, 8};
  parameter string STR = "hey";
endpackage
"#;

/// §26.3: a parameter the block imports has the package's value, as an
/// operand, a declared width, a bound and a case item, in the top module and
/// in an instance. It read as 0 or x.
#[test]
fn an_imported_parameter_has_the_package_value() {
    let out = messages(&format!(
        r#"{PARAMS}
module a(input logic [7:0] d, output logic [7:0] z);
  always_comb begin import v::PP; z = d + PP; end
  initial begin import v::*; bit [PP-1:0] w; int s; w = '1; s = PP; #1 $display("a %0d %h %0d", s, w, z); end
endmodule
module top;
  logic [7:0] d = 3, z;
  a u(.*);
  function automatic int f(int j); import v::*; return j + PP; endfunction
  initial begin
    #2 $display("f %0d", f(1));
    begin import v::*; int w = PP; $display("%0d %0d %0d %s", w, LL, A[1], STR); end
    begin import v::PP; bit [PP-1:0] w; int m[PP]; w = '1; $display("%h %0d %0d", w, $size(m), w[PP-1:PP-4]); end
    begin import v::PP; for (int i = PP - 2; i < PP; i++) $display("i %0d", i); end
    begin import v::PP; case (12) PP: $display("item"); default: $display("no"); endcase end
  end
endmodule
"#
    ));
    assert_eq!(
        out,
        ["a 12 fff 15", "f 13", "12 5 8 hey", "fff 12 15", "i 10", "i 11", "item"]
    );
}

/// §23.9: a nearer declaration hides the imported parameter, and the import
/// ends with its block.
#[test]
fn an_imported_parameter_follows_the_scope_rules() {
    let out = messages(&format!(
        r#"{PARAMS}
class base; int PP = 77; endclass
class K extends base;
  function int g(); import v::*; return PP; endfunction
  function int h(); return PP; endfunction
endclass
module top;
  localparam int LL = 99;
  initial begin
    K k;
    k = new;
    $display("%0d %0d", k.g(), k.h());
    begin import v::*; int PP; PP = 1; $display("%0d", PP); begin import v::PP; $display("%0d", PP); end end
    begin import v::LL; $display("%0d", LL); end
    $display("%0d", LL);
  end
endmodule
"#
    ));
    assert_eq!(out, ["12 77", "1", "12", "5", "99"]);
}
