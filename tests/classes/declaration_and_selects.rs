use xezim::simulate;

/// IEEE 1800-2023 §13.4.1 (#3074).
#[test]
fn signed_typedef_return() {
    let result = simulate(
        r#"
typedef int my_int;
class C;
  function int plain(); plain = -5; endfunction
  function my_int named(); named = -5; endfunction
endclass
module top;
  C c = new;
  initial begin
    $display("int %0d, negative %b", c.plain(), c.plain() < 0);
    $display("typedef %0d, negative %b", c.named(), c.named() < 0);
  end
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(lines, ["int -5, negative 1", "typedef -5, negative 1"]);
}

/// IEEE 1800-2023 §13.4 (#3073).
#[test]
fn packed_struct_method_result() {
    let result = simulate(
        r#"
typedef struct packed { bit [3:0] a; bit [3:0] b; } s_t;
class C;
  function s_t set(); set = 0; set.a = 3; endfunction
  function s_t swap(s_t x); swap = x; return {swap.b, swap.a}; endfunction
endclass
module top;
  C c = new;
  function automatic s_t set(); set = 0; set.a = 3; endfunction
  initial begin
    $display("module function %h", set());
    $display("method, write %h", c.set());
    $display("method, read %h", c.swap(8'h35));
  end
endmodule
"#,
        2000,
    )
    .expect("simulation");
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(
        lines,
        ["module function 30", "method, write 30", "method, read 53"]
    );
}
