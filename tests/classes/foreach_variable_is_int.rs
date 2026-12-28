//! The variable of a `foreach` over a fixed array, dynamic array or queue of
//! a class is an `int` (IEEE 1800-2023 §12.7.3). It was unsigned, so
//! `i - 1 < 0` was never true, and negative labels were skipped.

use std::process::Command;

const SRC: &str = r#"
module top;
  class C;
    int f [3], d [], q [$], a [int], u [bit [3:0]], ff [2][2], n [-2:2];
    function void fill();
      d = new[3]; q = '{1, 2, 3}; a[0] = 1; a[5] = 1; u[0] = 1;
    endfunction
    function void m();
      foreach (f[i]) if (i - 1 < 0) $display("T|method fixed %0d", i - 1);
      foreach (d[i]) if (i - 1 < 0) $display("T|method dynamic %0d", i - 1);
      foreach (q[i]) if (i - 1 < 0) $display("T|method queue %0d", i - 1);
      foreach (a[i]) if (i - 1 < 0) $display("T|method int key %0d", i - 1);
      foreach (u[i]) if (i - 4'd1 > 0) $display("T|method bit key %0d", i - 4'd1);
      foreach (ff[i, j]) if (i + j - 1 < 0) $display("T|method 2-D %0d", i + j - 1);
      foreach (n[i]) n[i] = 10 + i;
    endfunction
  endclass
  C c = new;
  initial begin
    c.fill();
    foreach (c.f[i]) if (i - 1 < 0) $display("T|handle fixed %0d", i - 1);
    foreach (c.d[i]) if (i - 1 < 0) $display("T|handle dynamic %0d", i - 1);
    foreach (c.q[i]) if (i - 1 < 0) $display("T|handle queue %0d", i - 1);
    foreach (c.a[i]) if (i - 1 < 0) $display("T|handle int key %0d", i - 1);
    foreach (c.u[i]) if (i - 4'd1 > 0) $display("T|handle bit key %0d", i - 4'd1);
    foreach (c.f[i]) begin #1; if (i - 1 < 0) $display("T|waiting fixed %0d", i - 1); end
    foreach (c.q[i]) begin #1; if (i - 1 < 0) $display("T|waiting queue %0d", i - 1); end
    foreach (c.d[i]) begin #1; if (i - 1 < 0) $display("T|waiting dynamic %0d", i - 1); end
    foreach (c.n[i]) begin #1; c.n[i] = 30 + i; end
    $display("T|labels, waiting %0d %0d %0d", c.n[-2], c.n[-1], c.n[2]);
    foreach (c.u[i]) begin #1; if (i - 4'd1 > 0) $display("T|waiting bit key %0d", i - 4'd1); end
    c.m(); $display("T|labels, method %0d %0d %0d", c.n[-2], c.n[-1], c.n[2]);
    foreach (c.n[i]) c.n[i] = 20 + i;
    $display("T|labels, handle %0d %0d %0d", c.n[-2], c.n[-1], c.n[2]);
  end
endmodule
"#;

#[test]
fn foreach_variable_over_a_class_array_is_signed() {
    let dir = std::env::temp_dir().join(format!("xezim_foreach_int_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.sv"), SRC).unwrap();
    // As compiled and interpreted methods, and compiled at the first call.
    for (key, val) in [
        ("XEZIM_COMPILE_METHODS", "1"),
        ("XEZIM_COMPILE_METHODS", "0"),
        ("XEZIM_METHOD_TIER", "0"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--no-cache", "--error-exit", "-s", "top", "t.sv"])
            .env(key, val)
            .current_dir(&dir)
            .output()
            .expect("spawn xezim");
        assert!(
            out.status.success(),
            "{key}={val}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8_lossy(&out.stdout);
        let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(
            got,
            [
                "T|handle fixed -1",
                "T|handle dynamic -1",
                "T|handle queue -1",
                "T|handle int key -1",
                "T|handle bit key 15",
                "T|waiting fixed -1",
                "T|waiting queue -1",
                "T|waiting dynamic -1",
                "T|labels, waiting 28 29 32",
                "T|waiting bit key 15",
                "T|method fixed -1",
                "T|method dynamic -1",
                "T|method queue -1",
                "T|method int key -1",
                "T|method bit key 15",
                "T|method 2-D -1",
                "T|labels, method 8 9 12",
                "T|labels, handle 18 19 22",
            ],
            "{key}={val}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
