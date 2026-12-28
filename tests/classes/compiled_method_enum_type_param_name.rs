//! §6.19.5.6, §6.20.3, §8.25: an enum `.name()` receiver typed by a class
//! type parameter must resolve that parameter's concrete enumeration after
//! the method has been compiled. A loop in the method admits it to the
//! compiled-method path; without that admission the interpreter resolves the
//! formal and local correctly.

use xezim::simulate;

fn gate_on() -> bool {
    super::compiled_method_test_env::eager()
}

const SRC: &str = r#"
typedef enum {A, B} e_t;

class c #(type E = int);
    function string get(E id);
        E local_id = id;
        string s = local_id.name();
        for (int i = 0; i < 1; i++);
        return s;
    endfunction
endclass

module top;
    initial begin
        c #(e_t) o = new;
        string s = o.get(B);
        if (s == "B") $display("TEST PASSED");
        else $display("TEST FAILED: name is \"%s\", expected \"B\"", s);
    end
endmodule
"#;

#[test]
fn enum_name_resolves_type_parameter_after_compilation() {
    if !gate_on() {
        return;
    }
    let sim = simulate(SRC, 100).expect("simulate failed");
    let messages: Vec<&str> = sim.output.iter().map(|line| line.message.as_str()).collect();
    assert!(
        messages.contains(&"TEST PASSED"),
        "missing TEST PASSED:\n{messages:?}"
    );
}
