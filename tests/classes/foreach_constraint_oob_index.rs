//! §18.5.8.1: invalid or out-of-bounds array indices in a `foreach`
//! constraint body are not automatically eliminated — the user must
//! exclude them with a predicate. Unguarded, the solve must fail
//! rather than pass on a phantom element; the guarded form solves.

fn run_sv(sv: &str) -> String {
    let sim = xezim::simulate(sv, 1000).unwrap();
    sim.output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn foreach_constraint_oob_index() {
    let out = run_sv(
        r#"
class C1; rand int A[];
  constraint c1 { A.size == 3; }
  constraint c2 { foreach (A[k]) A[k+1] > A[k]; }
endclass
class C2; rand int A[];
  constraint c1 { A.size == 3; }
  constraint c2 { foreach (A[k]) (k < A.size - 1) -> A[k+1] > A[k]; }
  constraint c3 { foreach (A[k]) A[k] inside {[0:100]}; }
endclass
class C3; rand int A[3];
  constraint c { foreach (A[k]) A[k+1] > A[k]; }
endclass
class C4; rand int A[];
  constraint c1 { A.size == 3; }
  constraint c2 { foreach (A[k]) A[k-1] < A[k]; }
endclass
class C5; rand int Q[$];
  constraint c1 { Q.size == 3; }
  constraint c2 { foreach (Q[k]) Q[k+1] > Q[k]; }
endclass
module t;
  C1 a = new; C2 b = new; C3 c = new; C4 d = new; C5 e = new;
  initial begin
    $display("oob r=%0d", a.randomize());
    $display("guarded r=%0d sorted=%0d", b.randomize(),
             (b.A[0] < b.A[1]) && (b.A[1] < b.A[2]));
    $display("fixed-oob r=%0d", c.randomize());
    $display("neg-oob r=%0d", d.randomize());
    $display("queue-oob r=%0d", e.randomize());
    $finish;
  end
endmodule
"#,
    );
    assert!(out.contains("oob r=0"), "{out}");
    assert!(out.contains("guarded r=1 sorted=1"), "{out}");
    assert!(out.contains("fixed-oob r=0"), "{out}");
    assert!(out.contains("neg-oob r=0"), "{out}");
    assert!(out.contains("queue-oob r=0"), "{out}");
}
