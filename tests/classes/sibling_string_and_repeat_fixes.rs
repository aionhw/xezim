//! Sibling string & repeat fixes (§6.12, §6.16, §6.16.3, §8.25, §12.7.2):
//! - #1824: compiled method local/formal declared by a type parameter bound to
//!   `string` or `real`
//! - #1829: character select of a `string` class property or collection element
//!   (`h.s[1]`, `this.s[1]`, `h.q[0][1]`) in interpreter and compiled methods
//! - #1833: `repeat (tick())` with non-blocking body evaluates `tick()` once

#[test]
fn string_type_param_prop_char_select_and_repeat_count_1824_1829_1833() {
    let sv = r#"
class StrBox #(type T = string);
  function int check_str(T arg);
    T v = "abc";
    if (v[1] != 98 || v.len() != 3 || arg[0] != 120 || arg.len() != 3) return 0;
    return 1;
  endfunction
endclass

class RealBox #(type T = real);
  function int check_real(T arg);
    T v = 2.5;
    if (v != 2.5 || arg != 3.5) return 0;
    return 1;
  endfunction
endclass

class StrProp;
  string s = "abc";
  string q[$];
  function new();
    q.push_back("xyz");
  endfunction
  function int check_prop_only();
    int sum = 0;
    for (int i = 0; i < 3; i++) sum += this.s[i];
    if (this.s[1] != 98 || this.s[100] != 0 || sum != 294) return 0;
    return 1;
  endfunction
  function int check_self();
    int sum = 0;
    for (int i = 0; i < 3; i++) sum += this.s[i];
    if (this.s[1] != 98 || this.s[100] != 0 || sum != 294) return 0;
    if (this.q[0][1] != 121) return 0;
    return 1;
  endfunction
endclass

module top;
  int cnt = 0;
  int x = 0;
  function int tick();
    cnt++;
    return cnt;
  endfunction

  initial begin
    StrBox#(string) bs = new;
    RealBox#(real) br = new;
    StrProp sp = new;
    int fails = 0;

    // #1824: type-parameter locals & formals bound to string / real
    for (int k = 0; k < 5; k++) begin
      if (!bs.check_str("xyz")) begin $display("FAIL 1824_str"); fails++; end
      if (!br.check_real(3.5)) begin $display("FAIL 1824_real"); fails++; end
    end

    // #1829: character select on string class property & collection element
    if (sp.s[1] != 98 || sp.s[100] != 0 || sp.q[0][1] != 121) begin
      $display("FAIL 1829_mod %0d %0d %0d", sp.s[1], sp.s[100], sp.q[0][1]); fails++;
    end
    for (int k = 0; k < 5; k++) begin
      if (!sp.check_prop_only()) begin $display("FAIL 1829_prop"); fails++; end
      if (!sp.check_self()) begin $display("FAIL 1829_method"); fails++; end
    end

    // #1833: non-blocking repeat count evaluated once
    repeat (tick()) x = x + 1;
    if (cnt != 1 || x != 1) begin
      $display("FAIL 1833 cnt=%0d x=%0d", cnt, x); fails++;
    end

    $display("FAILS=%0d", fails);
    $finish;
  end
endmodule
"#;
    // Test across interpreter and tier-0 compiled methods.
    for (compile, tier) in [("0", "0"), ("1", "0")] {
        let dir = std::env::temp_dir().join(format!(
            "xezim_sib_1824_{compile}_{tier}_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.sv");
        std::fs::write(&path, sv).unwrap();
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
            .env("XEZIM_COMPILE_METHODS", compile)
            .env("XEZIM_METHOD_TIER", tier)
            .args(["--simulate", "--no-cache", path.to_str().unwrap()])
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(
            text.contains("FAILS=0"),
            "compile={compile} tier={tier} output:\n{text}"
        );
    }
}

/// §6.16.3, §8.25 #1824: a string-returning call is evaluated once for its character.
#[test]
fn string_return_character_select_uses_result_type() {
    let design = r#"
class maker #(type T = string);
  int calls;
  function T make(); calls++; return "qrs"; endfunction
  function int pick(); return make()[2]; endfunction
  function int missing(); return make()[9]; endfunction
endclass
module top;
  int calls;
  function string label(); calls++; return "abc"; endfunction
  function logic [3:0] packed_value(); return 4'b0100; endfunction
  initial begin
    maker #(string) m = new;
    repeat (8) begin
      if (m.pick() != 115 || m.missing() != 0) $fatal(1, "incorrect character");
    end
    $display("methods=%0d", m.calls);
    $display("function=%0d", label()[1]);
    $display("calls=%0d", calls);
    $display("packed=%0d", packed_value()[2]);
  end
endmodule
"#;
    let result = xezim::simulate(design, 1000).expect("string return select");
    let output: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(output, ["methods=16", "function=98", "calls=1", "packed=1"]);
}

/// §7.4.5, §11.4.5 #1891: a comparison reads both unpacked dimensions.
#[test]
fn compiled_comparison_reads_fixed_array_rows() {
    let design = r#"
class matrix;
  rand int m[4][4];
  rand int r[4][4];
  constraint mirror {
    foreach (m[i,j]) m[i][j] inside {[0:99]};
    foreach (r[i,j]) r[i][j] == m[j][3-i];
  }
endclass
module top;
  function automatic bit validate(matrix obj);
    for (int i = 0; i < 4; i++)
      for (int j = 0; j < 4; j++)
        if (obj.r[i][j] != obj.m[j][3-i]) return 0;
    return 1;
  endfunction
  initial begin
    int ok = 0;
    repeat (30) begin
      automatic matrix obj = new;
      if (obj.randomize() && validate(obj)) ok++;
    end
    $display("matches=%0d", ok);
  end
endmodule
"#;
    let result = xezim::simulate(design, 1000).expect("array comparison");
    let output: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(output, ["matches=30"]);
}
