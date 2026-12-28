//! IEEE 1800-2023 §6.16, §7.12, §11.2.1, §13.4.3: a constant expression can
//! call a built-in method of a parameter and a constant function with array
//! and string arguments.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// In the localparams of an instantiated module, for package and overridden
/// parameters.
#[test]
fn string_and_array_methods() {
    let got = lines(
        r#"
package p; parameter string STR = "abc"; parameter int IA[3] = '{4, 5, 6}; typedef enum {X = 3, Y = 7} e_t; parameter e_t E = Y; endpackage
module c #(parameter string S = "", parameter int A[3] = '{0, 0, 0});
  localparam int L = p::STR.len(), M = S.len(), T = A.sum(), U = p::IA.sum(), V = A.sum() with (item > 1 ? item : 0);
  localparam string C = S.toupper(), D = p::STR.substr(1, 2);
  localparam int N = S.compare("hello"), G = S.getc(0);
  logic [S.len()-1:0] bus;
  if (S.len() == 5) begin : g initial $display("T|gen"); end
  initial $display("T|%0d %0d %0d %0d %0d %s %s %0d %0d %0d", L, M, T, U, V, C, D, N, G, $bits(bus));
endmodule
module top; c #(.S("hello"), .A('{1, 2, 3})) u(); endmodule
"#,
    );
    assert_eq!(got, ["gen", "3 5 6 15 5 HELLO bc 0 104 5",]);
}

/// Array and string formals, `foreach`, `break` and `continue`.
#[test]
fn functions_with_arrays_and_strings() {
    let got = lines(
        r#"
package p;
  parameter int IA[3] = '{4, 5, 6};
  typedef int a3_t[3];
  function automatic int sumf(input int a[3]); int s = 0; foreach (a[i]) s += a[i]; return s; endfunction
  function automatic int first(input a3_t a, int v); foreach (a[i]) begin if (a[i] < v) continue; return i; end return -1; endfunction
  function automatic int upto(input int a[3], int v); int n = 0; for (int i = 0; i < 3; i++) begin if (a[i] == v) break; n++; end return n; endfunction
  function automatic string rep(string s, int n); string r = ""; repeat (n) r = {r, s}; return r; endfunction
  function automatic a3_t dbl(a3_t a); foreach (a[i]) dbl[i] = 2 * a[i]; endfunction
endpackage
module c #(parameter int A[3] = '{0, 0, 0}, parameter string S = "q");
  localparam int X = p::sumf(A), Y = p::sumf(p::IA), Z = p::first(p::IA, 5), W = p::upto(A, 3), V = p::sumf('{7, 8, 9});
  localparam string R = p::rep(S, 3); localparam p::a3_t D = p::dbl(A); localparam int B = D[2];
  initial $display("T|%0d %0d %0d %0d %0d %s %0d", X, Y, Z, W, V, R, B);
endmodule
module top; c #(.A('{1, 2, 3}), .S("ab")) u(); endmodule
"#,
    );
    assert_eq!(got, ["6 15 1 2 24 ababab 6"]);
}
