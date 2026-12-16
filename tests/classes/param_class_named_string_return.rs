//! IEEE 1800-2023 §8.25, §13.4.1: the return variable named after a function
//! of a parameterized class has the return type as the receiver's
//! specialization binds it. With `T` bound to `string`, `f = "hello"` kept
//! only the last four characters (`ello`): the variable started as a 32-bit
//! integral value, while an explicit `return "hello"` gave the whole string.

use xezim::simulate;

fn output(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

#[test]
fn named_return_of_a_string_specialization_keeps_the_whole_string() {
    let out = output(
        r#"
class P #(type T = string);
  function T named(); named = "hello"; endfunction
  function T grown(); grown = "hel"; grown = {grown, "lo!"}; endfunction
  function T explicit(); return "hello"; endfunction
endclass
class D #(type T = int);
  function T named(); named = "hello"; endfunction
endclass
module tb;
  initial begin
    automatic P #(string) p = new();
    automatic D #(string) d = new();
    $display("R '%s' '%s' '%s' '%s'", p.named(), p.grown(), p.explicit(), d.named());
  end
endmodule
"#,
    );
    assert_eq!(out, ["R 'hello' 'hello!' 'hello' 'hello'"], "{out:?}");
}

/// Guard: an integral specialization keeps its integral return variable.
#[test]
fn named_return_of_an_integral_specialization_stays_integral() {
    let out = output(
        r#"
class P #(type T = string);
  function T named(); named = 40; named = named + 2; endfunction
endclass
module tb;
  initial begin
    automatic P #(int) p = new();
    automatic P #(bit [7:0]) b = new();
    $display("R %0d %0d", p.named(), b.named());
  end
endmodule
"#,
    );
    assert_eq!(out, ["R 42 42"], "{out:?}");
}
