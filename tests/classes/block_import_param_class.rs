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
