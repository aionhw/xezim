//! §6.18, §7.8, §26.3: a type is declared before it is used, wherever a
//! declaration names one: a port, a member, an index, a parameter, a package.

fn error_of(src: &str) -> String {
    match xezim::simulate(src, 10) {
        Ok(sim) => panic!("accepted: {src}\n{:?}", sim.output),
        Err(e) => e,
    }
}

#[test]
fn an_undeclared_type_is_an_error() {
    for src in [
        "module s(input foo_t x); endmodule module top; s u(); endmodule",
        "module s(x); input foo_t x; endmodule module top; endmodule",
        "module top; typedef struct {foo_t x; int y;} s_t; s_t s; endmodule",
        "module top; struct {int m[foo_t];} s; endmodule",
        "module top; int a[foo_t]; endmodule",
        "class C; int a[foo_t]; endclass module top; endmodule",
        "module top; typedef foo_t t[2]; endmodule",
        "module top; wire foo_t w; endmodule",
        "module top; localparam foo_t P = 0; endmodule",
        "module top #(parameter type T = foo_t); endmodule",
        "class C #(foo_t P = 0); endclass module top; endmodule",
        "package p; typedef int t; endpackage module top; p::foo_t x; endmodule",
    ] {
        let e = error_of(src);
        assert!(
            e.contains("foo_t' is not declared") || e.contains("foo_t' is not a declared type"),
            "{src}\n{e}"
        );
    }
}

/// A name in a dimension is a size, too (§7.4), and a package can hand on the
/// names of another one (§26.6).
#[test]
fn declared_types_and_sizes_are_legal() {
    for src in [
        "package p; localparam int N = 2; typedef enum {A, B} e_t; endpackage
         module top; int a[p::N]; int b[p::e_t]; int c[p::B]; endmodule",
        "package p; typedef int t; endpackage package q; import p::*; export p::*; endpackage
         module top; q::t x; endmodule",
        "module top #(N = 2); int a[N]; struct {int m[N];} s; endmodule",
        "module top; enum {Z, X} e; int a[X]; for (genvar i = 1; i < 3; i++) begin : g int b[i]; end endmodule",
        "module top; function int two(); return 2; endfunction int a[two()]; endmodule",
        "interface bus; endinterface module s(bus b); endmodule module top; bus b(); s u(b); endmodule",
        "module unused(missing_if b); endmodule module top; endmodule",
        "class C #(type T = int, int N = 2); T a[N]; int m[T]; endclass module top; C #(byte, 3) c = new; endmodule",
    ] {
        if let Err(e) = xezim::simulate(src, 10) {
            panic!("rejected: {src}\n{e}");
        }
    }
}
